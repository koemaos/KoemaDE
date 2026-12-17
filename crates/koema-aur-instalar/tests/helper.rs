//! The helper's refusals and its one way to success, run as a plain user against a fake `pacman` and
//! folders of the test's own (`Paths` is the seam; the program has no other). Nothing here runs the
//! real `pacman`, `pkexec` or `sudo`.

use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use koema_aur_instalar::{Error, Paths, parse_file_name, run};

struct Rig {
    root: PathBuf,
    paths: Paths,
    uid: String,
}

fn sha(bytes: &[u8]) -> String {
    let mut child = Command::new("sha256sum").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()[..64].to_owned()
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("aur-instalar-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("var/cache")).unwrap();
        for folder in [&root, &root.join("var"), &root.join("var/cache")] {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::create_dir(root.join("user")).unwrap();
        let uid = fs::metadata(&root).unwrap().uid();
        let script = format!(
            r#"#!/bin/sh
d='{d}'
case " $* " in
  *" --print "*) printf '%s\n' "$@" > "$d/plan-args"; cat "$d/plan"; exit $(cat "$d/plan-exit" 2>/dev/null || echo 0);;
esac
printf '%s\n' "$@" > "$d/real-args"; env > "$d/env"; pwd > "$d/cwd"
[ -f "$d/hook" ] && . "$d/hook"
cat "$d/real-out" 2>/dev/null
exit $(cat "$d/real-exit" 2>/dev/null || echo 0)
"#,
            d = root.join("fake").display()
        );
        fs::create_dir(root.join("fake")).unwrap();
        fs::write(root.join("pacman"), script).unwrap();
        fs::set_permissions(root.join("pacman"), fs::Permissions::from_mode(0o755)).unwrap();
        let paths = Paths {
            cache: root.join("var/cache/koema-aur"),
            check_from: root.clone(),
            owner: uid,
            pacman: root.join("pacman"),
            lock: root.join("db.lck"),
            ignore_signals: false,
        };
        Self { root, paths, uid: uid.to_string() }
    }

    fn fake(&self, file: &str) -> PathBuf {
        self.root.join("fake").join(file)
    }

    /// A package file of the user's, with the plan pacman will print for it.
    fn package(&self, name: &str, content: &[u8]) -> (String, PathBuf) {
        let path = self.root.join("user").join(name);
        fs::write(&path, content).unwrap();
        let (n, v) = parse_file_name(name).unwrap();
        let mut plan = fs::read_to_string(self.fake("plan")).unwrap_or_default();
        plan.push_str(&format!("{n} {v}\n"));
        fs::write(self.fake("plan"), plan).unwrap();
        (sha(content), path)
    }

    fn args(pairs: &[(&str, &Path)]) -> Vec<String> {
        pairs.iter().flat_map(|(hash, path)| [(*hash).to_owned(), path.display().to_string()]).collect()
    }

    fn go(&self, args: &[String]) -> (Result<(), Error>, String) {
        let mut out = Vec::new();
        let result = run(args, Some(&self.uid), &self.paths, &mut &b"go\n"[..], &mut out);
        (result, String::from_utf8_lossy(&out).into_owned())
    }

    fn cache_is_empty(&self) -> bool {
        fs::read_dir(&self.paths.cache).map(|mut d| d.next().is_none()).unwrap_or(true)
    }

    fn pacman_never_installed(&self) -> bool {
        !self.fake("real-args").exists()
    }
}

#[test]
fn the_copies_are_installed_with_a_fixed_environment_and_nothing_is_left() {
    // the test's own environment is full: that is what the fake must not see
    assert!(std::env::var_os("CARGO_PKG_NAME").is_some() && std::env::var_os("PATH").is_some());
    let rig = Rig::new("ok");
    let (hash, path) = rig.package("toy-1.0-2-x86_64.pkg.tar.zst", b"first");
    let (hash2, path2) = rig.package("other-1:3.1_b-1-any.pkg.tar.xz", b"second");
    fs::write(rig.fake("real-out"), "installing toy\nfinished\n").unwrap();
    let (result, out) = rig.go(&Rig::args(&[(&hash, &path), (&hash2, &path2)]));
    assert_eq!(result, Ok(()));
    assert_eq!(out, "start\n> installing toy\n> finished\n");
    let real: Vec<String> = fs::read_to_string(rig.fake("real-args")).unwrap().lines().map(str::to_owned).collect();
    assert_eq!(real[..3], ["-U", "--noconfirm", "--"]);
    // the copies, in the folder of the helper, never the user's files, and not one more option
    assert!(real[3..].iter().all(|file| file.starts_with(rig.paths.cache.to_str().unwrap()) && !file.starts_with(rig.root.join("user").to_str().unwrap())));
    assert_eq!(real.len(), 5);
    let plan: Vec<String> = fs::read_to_string(rig.fake("plan-args")).unwrap().lines().map(str::to_owned).collect();
    assert_eq!(plan[..6], ["-U", "--noconfirm", "--print", "--print-format", "%n %v", "--"]);
    let env = fs::read_to_string(rig.fake("env")).unwrap();
    let keys: Vec<&str> = env.lines().filter_map(|line| line.split('=').next()).collect();
    for key in keys {
        assert!(["PATH", "LC_ALL", "PWD", "SHLVL", "_", "OLDPWD"].contains(&key), "the fake saw {key}");
    }
    assert!(env.contains("LC_ALL=C.UTF-8\n") && env.contains("PATH=/usr/local/sbin:/usr/local/bin:/usr/bin\n"));
    assert_eq!(fs::read_to_string(rig.fake("cwd")).unwrap(), "/\n");
    assert!(rig.cache_is_empty(), "the folder of the run stayed");
}

#[test]
fn what_is_not_a_plain_file_of_the_caller_is_refused_and_pacman_never_runs() {
    let rig = Rig::new("files");
    let (hash, good) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    let user = rig.root.join("user");
    // a symbolic link, even to a file with the right hash
    let link = user.join("link-1-1-any.pkg.tar.zst");
    symlink(&good, &link).unwrap();
    // a second hard link
    let twin = user.join("twin-1-1-any.pkg.tar.zst");
    fs::hard_link(&good, &twin).unwrap();
    // a FIFO: opening it for reading must not hang
    let fifo = user.join("fifo-1-1-any.pkg.tar.zst");
    assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    // a folder
    let folder = user.join("dir-1-1-any.pkg.tar.zst");
    fs::create_dir(&folder).unwrap();
    // a file that is not there
    let missing = user.join("none-1-1-any.pkg.tar.zst");
    // bigger than 4 GiB (sparse)
    let big = user.join("big-1-1-any.pkg.tar.zst");
    File::create(&big).unwrap().set_len(5 << 30).unwrap();
    for path in [&link, &twin, &fifo, &folder, &missing, &big] {
        let (result, out) = rig.go(&Rig::args(&[(&hash, path)]));
        assert!(matches!(result, Err(Error::BadFile(_))), "{}: {result:?}", path.display());
        assert!(out.is_empty());
    }
    // and with the link gone, the original still works
    fs::remove_file(&twin).unwrap();
    fs::remove_file(&link).unwrap();
    assert_eq!(rig.go(&Rig::args(&[(&hash, &good)])).0, Ok(()));
    // the same good file, but the caller is somebody else
    let mut out = Vec::new();
    let other = (rig.uid.parse::<u32>().unwrap() + 1).to_string();
    let result = run(&Rig::args(&[(&hash, &good)]), Some(&other), &rig.paths, &mut &b"go\n"[..], &mut out);
    assert!(matches!(result, Err(Error::BadFile(_))), "{result:?}");
    // every refusal left no folder behind; only the last run installed
    assert!(rig.cache_is_empty());
}

#[test]
fn a_file_that_is_not_what_was_hashed_refuses_everything() {
    let rig = Rig::new("hash");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    let (hash2, path2) = rig.package("b-1-1-any.pkg.tar.zst", b"more");
    // swapped between the Loja's hash and the helper's reading
    fs::write(&path2, b"something else").unwrap();
    let (result, out) = rig.go(&Rig::args(&[(&hash, &path), (&hash2, &path2)]));
    assert_eq!(result, Err(Error::Changed("b-1-1-any.pkg.tar.zst".into())));
    assert!(out.is_empty() && rig.pacman_never_installed() && !rig.fake("plan-args").exists() && rig.cache_is_empty());
}

#[test]
fn arguments_that_are_not_pairs_of_a_hash_and_a_safe_absolute_path_are_usage() {
    let rig = Rig::new("usage");
    let (hash, good) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    let user = rig.root.join("user");
    let sample = |name: &str| user.join(name);
    let strings = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let mut cases: Vec<Vec<String>> = vec![
        vec![],
        strings(&[&hash]),
        strings(&["--overwrite", good.to_str().unwrap()]),
        strings(&["--config", "/etc/x", &hash, good.to_str().unwrap()]),
        strings(&[&hash.to_uppercase(), good.to_str().unwrap()]),
        strings(&[&hash[..63], good.to_str().unwrap()]),
        strings(&[&hash, "a-1-1-any.pkg.tar.zst"]),
        strings(&[&hash, sample("-a-1-1-any.pkg.tar.zst").to_str().unwrap()]),
        strings(&[&hash, sample(".a-1-1-any.pkg.tar.zst").to_str().unwrap()]),
        strings(&[&hash, sample("a-1-1-any.pkg.tar.zst\n").to_str().unwrap()]),
        strings(&[&hash, sample("a b-1-1-any.pkg.tar.zst").to_str().unwrap()]),
        strings(&[&hash, sample("a-1-1-any.pkg.tar.bz2").to_str().unwrap()]),
        strings(&[&hash, sample("a-1-any.pkg.tar.zst").to_str().unwrap()]),
        strings(&[&hash, sample("a-1-1-any.zst").to_str().unwrap()]),
        // the same name twice
        strings(&[&hash, good.to_str().unwrap(), &hash, good.to_str().unwrap()]),
    ];
    // 41 files
    cases.push((0..41).flat_map(|n| [hash.clone(), good.display().to_string().replace("a-1-1", &format!("f{n}-1-1"))]).collect());
    for case in cases {
        let (result, out) = rig.go(&case);
        assert_eq!(result, Err(Error::Usage), "{case:?}");
        assert!(out.is_empty());
    }
    assert!(rig.pacman_never_installed() && !rig.fake("plan-args").exists() && rig.cache_is_empty());
    // 40 files are fine
    let rig = Rig::new("forty");
    let mut pairs = Vec::new();
    for n in 0..40 {
        let (hash, path) = rig.package(&format!("f{n}-1-1-any.pkg.tar.zst"), format!("{n}").as_bytes());
        pairs.push((hash, path));
    }
    let args = Rig::args(&pairs.iter().map(|(h, p)| (h.as_str(), p.as_path())).collect::<Vec<_>>());
    assert_eq!(rig.go(&args).0, Ok(()));
}

#[test]
fn the_names_of_files_are_read_as_pacman_reads_them() {
    assert_eq!(parse_file_name("toy-1.0-2-x86_64.pkg.tar.zst"), Some(("toy".into(), "1.0-2".into())));
    assert_eq!(parse_file_name("lib-foo-bar-1:2.0_rc1+git-3-any.pkg.tar.xz"), Some(("lib-foo-bar".into(), "1:2.0_rc1+git-3".into())));
    assert_eq!(parse_file_name("a_b+c.d-1-1-any.pkg.tar.gz"), Some(("a_b+c.d".into(), "1-1".into())));
    for bad in ["-a-1-1-any.pkg.tar.zst", ".a-1-1-any.pkg.tar.zst", "a-1-1-any.pkg.tar.bz2", "a-1-any.pkg.tar.zst", "a b-1-1-any.pkg.tar.zst", "a\n-1-1-any.pkg.tar.zst", ".pkg.tar.zst", "a;b-1-1-any.pkg.tar.zst"] {
        assert_eq!(parse_file_name(bad), None, "{bad:?}");
    }
}

#[test]
fn without_a_real_pkexec_caller_it_does_nothing() {
    let rig = Rig::new("caller");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    for uid in [None, Some("0"), Some(""), Some("root"), Some("-1"), Some("1000 ")] {
        let result = run(&Rig::args(&[(&hash, &path)]), uid, &rig.paths, &mut &b"go\n"[..], &mut Vec::new());
        assert_eq!(result, Err(Error::NotPkexec), "{uid:?}");
    }
    assert!(rig.pacman_never_installed() && !rig.paths.cache.exists());
}

#[test]
fn a_folder_that_others_can_write_or_that_is_a_link_is_refused() {
    for (what, bend) in [
        ("cache-group", 0o775u32),
        ("cache-other", 0o757),
    ] {
        let rig = Rig::new(what);
        let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
        fs::create_dir(&rig.paths.cache).unwrap();
        fs::set_permissions(&rig.paths.cache, fs::Permissions::from_mode(bend)).unwrap();
        assert!(matches!(rig.go(&Rig::args(&[(&hash, &path)])).0, Err(Error::Io(_))), "{what}");
        assert!(rig.pacman_never_installed());
    }
    // a parent others can write
    let rig = Rig::new("parent");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    fs::set_permissions(rig.root.join("var/cache"), fs::Permissions::from_mode(0o777)).unwrap();
    assert!(matches!(rig.go(&Rig::args(&[(&hash, &path)])).0, Err(Error::Io(_))));
    // the cache is a link to somewhere else
    let rig = Rig::new("link");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    symlink(rig.root.join("user"), &rig.paths.cache).unwrap();
    assert!(matches!(rig.go(&Rig::args(&[(&hash, &path)])).0, Err(Error::Io(_))));
    assert!(rig.pacman_never_installed() && fs::read_dir(rig.root.join("user")).unwrap().count() == 1);
    // the cache is not under the checked folder
    let mut rig = Rig::new("outside");
    rig.paths.check_from = rig.root.join("user");
    assert!(matches!(rig.go(&[]).0, Err(Error::NotPkexec | Error::Usage)));
    let (hash, path) = rig.package("b-1-1-any.pkg.tar.zst", b"data");
    assert!(matches!(rig.go(&Rig::args(&[(&hash, &path)])).0, Err(Error::Io(_))));
}

#[test]
fn what_pacman_would_install_must_be_exactly_the_files() {
    // (what pacman prints, its exit code)
    let cases = [
        ("toy 1.0-1\nlibdep 2-1\n", 0),
        ("", 0),
        ("toy 9.9-1\n", 0),
        ("other 1.0-1\n", 0),
        ("toy 1.0-1\ntoy 1.0-1\n", 0),
        ("toy 1.0-1\n", 1),
    ];
    for (n, (printed, exit)) in cases.into_iter().enumerate() {
        let rig = Rig::new(&format!("plan{n}"));
        let (hash, path) = rig.package("toy-1.0-1-any.pkg.tar.zst", b"data");
        fs::write(rig.fake("plan"), printed).unwrap();
        fs::write(rig.fake("plan-exit"), exit.to_string()).unwrap();
        let (result, out) = rig.go(&Rig::args(&[(&hash, &path)]));
        assert!(matches!(result, Err(Error::Plan(_))), "{printed:?}: {result:?}");
        assert!(out.is_empty() && rig.pacman_never_installed() && rig.cache_is_empty());
    }
}

#[test]
fn pacmans_lock_and_a_reader_that_left_stop_it_before_it_starts() {
    let rig = Rig::new("lock");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    File::create(&rig.paths.lock).unwrap();
    let (result, out) = rig.go(&Rig::args(&[(&hash, &path)]));
    assert_eq!(result, Err(Error::Locked));
    assert!(out.is_empty() && rig.pacman_never_installed() && rig.cache_is_empty());
    fs::remove_file(&rig.paths.lock).unwrap();
    // nobody reads the output: it is not started
    struct Gone;
    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }
    let result = run(&Rig::args(&[(&hash, &path)]), Some(&rig.uid), &rig.paths, &mut &b"go\n"[..], &mut Gone);
    assert_eq!(result, Err(Error::Closed));
    assert!(rig.pacman_never_installed() && rig.cache_is_empty());
}

#[test]
fn without_the_go_after_start_nothing_is_installed() {
    let rig = Rig::new("go");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    // cancelled (the end is closed), cut in the middle, another word
    for answer in [&b""[..], b"go", b"no\n"] {
        let mut out = Vec::new();
        let result = run(&Rig::args(&[(&hash, &path)]), Some(&rig.uid), &rig.paths, &mut &answer[..], &mut out);
        assert_eq!((result, out.as_slice()), (Err(Error::Closed), &b"start\n"[..]), "{answer:?}");
        assert!(rig.pacman_never_installed() && rig.cache_is_empty());
    }
}

#[test]
fn a_failing_pacman_is_told_its_lines_are_cleaned_and_the_folder_is_erased() {
    let rig = Rig::new("fail");
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    let long = "x".repeat(900);
    fs::write(rig.fake("real-out"), format!("error: \u{1b}[31mred\u{1b}[0m\rtail\n{long}\nlast line without a newline")).unwrap();
    fs::write(rig.fake("real-exit"), "1").unwrap();
    let (result, out) = rig.go(&Rig::args(&[(&hash, &path)]));
    assert_eq!(result, Err(Error::PacmanFailed));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[..3], ["start", "> error: [31mred[0mtail", &format!("> {}", "x".repeat(400))]);
    assert_eq!(lines[3], "> last line without a newline");
    assert!(out.chars().all(|c| c == '\n' || !c.is_control()));
    assert!(rig.cache_is_empty());
}

#[test]
fn signals_do_not_stop_it_once_pacman_runs() {
    let mut rig = Rig::new("signals");
    rig.paths.ignore_signals = true;
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    // the fake pacman signals its parent, which is this very process
    fs::write(rig.fake("hook"), "kill -HUP $PPID; kill -INT $PPID; kill -TERM $PPID; kill -PIPE $PPID\n").unwrap();
    fs::write(rig.fake("real-out"), "still going\n").unwrap();
    let (result, out) = rig.go(&Rig::args(&[(&hash, &path)]));
    assert_eq!(result, Ok(()));
    assert!(out.ends_with("> still going\n"), "{out}");
    assert!(rig.cache_is_empty());
}

#[test]
fn an_old_folder_of_ours_is_erased_and_nothing_else_is() {
    let rig = Rig::new("old");
    fs::create_dir(&rig.paths.cache).unwrap();
    fs::set_permissions(&rig.paths.cache, fs::Permissions::from_mode(0o700)).unwrap();
    let hex = |c: char| c.to_string().repeat(32);
    let (old, young, other, link_name) = (format!("run-{}", hex('a')), format!("run-{}", hex('b')), "keep-me".to_owned(), format!("run-{}", hex('c')));
    for name in [&old, &young, &other] {
        fs::create_dir(rig.paths.cache.join(name)).unwrap();
        fs::write(rig.paths.cache.join(name).join("x"), "x").unwrap();
    }
    symlink(rig.root.join("user"), rig.paths.cache.join(&link_name)).unwrap();
    let a_week_ago = SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
    for name in [&old, &other] {
        File::open(rig.paths.cache.join(name)).unwrap().set_modified(a_week_ago).unwrap();
    }
    let (hash, path) = rig.package("a-1-1-any.pkg.tar.zst", b"data");
    assert_eq!(rig.go(&Rig::args(&[(&hash, &path)])).0, Ok(()));
    assert!(!rig.paths.cache.join(&old).exists(), "an old folder of ours stayed");
    assert!(rig.paths.cache.join(&young).exists() && rig.paths.cache.join(&other).exists(), "something that is not an old folder of ours was erased");
    assert!(fs::symlink_metadata(rig.paths.cache.join(&link_name)).is_ok() && rig.root.join("user").exists());
}
