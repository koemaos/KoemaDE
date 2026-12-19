//! T2: an AppImage is never run to be read, and the process that reads it is in a sandbox without
//! network and without the person's files. The probes use the library's own sandbox command and
//! the real `bwrap`; each has a control outside it, so a "blocked" is not a probe that never worked.

mod common;

use std::{
    fs::{self, File},
    io::Write,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use backhand::compression::Compressor;
use common::*;
use koema_appimage::{
    Error,
    confine::{LIMITS, Limits, command, read, read_with, run},
};

fn script(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("probe.sh");
    fs::write(&path, format!("#!/usr/bin/bash\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Runs `command` to the end, again while the file to run is "busy": the descriptor this test
/// wrote it through lives, for a moment, in the child that another test's thread has just forked
/// (it is closed on exec, not on fork), and the kernel refuses to run a file open for writing.
fn output_of(command: &mut Command) -> std::process::Output {
    for _ in 0..500 {
        match command.output() {
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return other.unwrap(),
        }
    }
    panic!("the file to run was busy for five seconds: {command:?}");
}

fn limits() -> Limits {
    LIMITS.clone()
}

const PROBE: &str = r#"read -r -n 8 head
echo "stdin=$head"
if (exec 3<>/dev/tcp/127.0.0.1/$1) ; then echo net=reached; else echo net=blocked; fi
if [ -r "$2" ]; then echo file=read; else echo file=blocked; fi
echo "home=${HOME-unset} ssh=${SSH_AUTH_SOCK-unset} wayland=${WAYLAND_DISPLAY-unset}"
if (echo x > /tmp/probe) ; then echo tmp=writable; else echo tmp=blocked; fi
if (echo x > /usr/probe) ; then echo usr=writable; else echo usr=blocked; fi
if (echo x > /koema-inner) ; then echo inner=writable; else echo inner=blocked; fi"#;

#[test]
fn the_confined_probe_reaches_neither_the_network_nor_the_home() {
    let dir = scratch("probe");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let secret = dir.join("home/.ssh/id_test");
    fs::create_dir_all(secret.parent().unwrap()).unwrap();
    fs::write(&secret, "not a key").unwrap();
    let probe = script(&dir, PROBE);
    let input = write(&dir, "input", b"stdin-ok\n");
    let args = [port.as_str(), secret.to_str().unwrap()];

    // control: the same probe, not confined, reaches the listener and the file
    let control = output_of(Command::new(&probe).args(args).stdin(File::open(&input).unwrap()));
    let control = String::from_utf8(control.stdout).unwrap();
    assert!(
        control.contains("net=reached") && control.contains("file=read"),
        "{control}"
    );
    listener.set_nonblocking(true).unwrap();
    let _connection = listener.accept().expect("the control connected");

    let mut confined = command(&probe, &args, &limits());
    confined
        .env("HOME", dir.join("home"))
        .env("SSH_AUTH_SOCK", "/run/user/1000/ssh")
        .env("WAYLAND_DISPLAY", "wayland-0")
        .stdin(File::open(&input).unwrap());
    let out = String::from_utf8(confined.output().unwrap().stdout).unwrap();
    for expected in [
        "stdin=stdin-ok",
        "net=blocked",
        "file=blocked",
        "home=unset ssh=unset wayland=unset",
        "tmp=writable",
        "usr=blocked",
        "inner=blocked",
    ] {
        assert!(out.contains(expected), "missing {expected:?} in\n{out}");
    }
    // and nothing came through the listener
    assert!(listener.accept().is_err());
}

#[test]
fn the_library_runs_the_probe_with_the_file_as_its_input() {
    let dir = scratch("run");
    let probe = script(&dir, "read -r -n 8 head; echo \"got=$head\"");
    let out = run(
        &probe,
        &[],
        File::open(write(&dir, "in", b"abcdefgh\n")).unwrap(),
        &limits(),
    )
    .unwrap();
    assert_eq!(out, b"got=abcdefgh\n");
}

#[test]
fn a_reader_that_loops_is_killed_by_the_wall_clock_and_by_the_cpu_limit() {
    let dir = scratch("loop");
    let probe = script(&dir, "while :; do :; done");
    let input = || File::open(write(&dir, "in", b"x")).unwrap();

    let started = Instant::now();
    let wall = Limits {
        wall: Duration::from_secs(1),
        cpu: 600,
        ..limits()
    };
    assert!(matches!(run(&probe, &[], input(), &wall), Err(Error::Timeout)));
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );

    let started = Instant::now();
    let cpu = Limits {
        wall: Duration::from_secs(20),
        cpu: 1,
        ..limits()
    };
    assert!(matches!(run(&probe, &[], input(), &cpu), Err(Error::ReaderDied)));
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );

    // a reader that says its piece and then hangs is killed too
    let hang = script(&dir, "echo done; /usr/bin/sleep 600");
    assert!(matches!(run(&hang, &[], input(), &wall), Err(Error::Timeout)));
}

#[test]
fn a_reader_that_asks_for_too_much_memory_is_stopped() {
    let dir = scratch("memory");
    let probe = script(
        &dir,
        r#"a=$(printf '%*s' 300000000 x) && echo "allocated=${#a}" || echo "allocated=no""#,
    );
    let input = || File::open(write(&dir, "in", b"x")).unwrap();
    let roomy = Limits {
        memory: 4 << 30,
        ..limits()
    };
    assert_eq!(
        run(&probe, &[], input(), &roomy).unwrap(),
        b"allocated=300000000\n"
    );
    let tight = Limits {
        memory: 200 << 20,
        ..limits()
    };
    let out = run(&probe, &[], input(), &tight);
    assert!(!matches!(&out, Ok(o) if o.starts_with(b"allocated=3")), "{out:?}");
}

#[test]
fn the_answer_is_capped_and_a_reader_that_dies_has_no_answer() {
    let dir = scratch("cap");
    let input = || File::open(write(&dir, "in", b"x")).unwrap();
    let endless = script(&dir, "while :; do echo yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy; done");
    let started = Instant::now();
    let small = Limits {
        answer: 1000,
        ..limits()
    };
    assert!(matches!(
        run(&endless, &[], input(), &small),
        Err(Error::AnswerTooBig)
    ));
    assert!(started.elapsed() < Duration::from_secs(5));
    let died = script(&dir, "echo partial; exit 3");
    assert!(matches!(
        run(&died, &[], input(), &limits()),
        Err(Error::ReaderDied)
    ));
    assert!(matches!(
        run(&dir.join("missing"), &[], input(), &limits()),
        Err(Error::NoReader)
    ));
}

fn answer_of(dir: &Path, json: &str) -> koema_appimage::Info {
    let json = json.replace('\'', "'\\''");
    let probe = script(dir, &format!("echo -n '{json}'"));
    let file = write(dir, "x.AppImage", b"not even read");
    read_with(&probe, &file, &limits())
}

#[test]
fn the_answer_of_the_reader_is_checked_again() {
    let dir = scratch("answer");
    let ok = r#"{"read":{"name":"Fine","comment":null,"categories":["Utility"],"terminal":false,"version":null,"wm_class":null,"icon":null,"icon_note":"missing","update_info":null}}"#;
    let info = answer_of(&dir, ok);
    assert!(info.unread.is_none(), "{:?}", info.unread);
    assert_eq!(info.name, "Fine");
    let name = |n: &str| ok.replace("Fine", n);
    let bad = [
        name("line\\nbreak"),
        name("[Desktop Action x]\\r"),
        name(&["\\u202", "eevil"].concat()),
        name(""),
        ok.replace("Utility", "Settings"),
        ok.replace(
            r#""icon":null,"icon_note":"missing""#,
            r#""icon":null,"icon_note":null"#,
        ),
        ok.replace(r#""icon":null"#, r#""icon":"aGVsbG8=""#)
            .replace("missing", "damaged")
            .replace(r#""damaged""#, "null"),
        ok.replace(r#""update_info":null"#, r#""update_info":"sh -c evil""#),
        ok.replace(r#""wm_class":null"#, r#""wm_class":"a b""#),
        ok.replace("}}", r#","extra":1}}"#),
        "not json".to_string(),
        r#"{"read":{"name":"x"}}"#.to_string(),
    ];
    for json in bad {
        let info = answer_of(&dir, &json);
        assert!(
            matches!(info.unread, Some(Error::AnswerInvalid)),
            "{json}: {:?}",
            info.unread
        );
        assert!(info.icon.is_none() && info.categories.is_empty());
        assert_eq!(info.name, "x", "the file's own name is used");
    }
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

#[test]
fn an_appimage_that_would_leave_a_sentinel_if_run_is_read_and_never_run() {
    let dir = scratch("sentinel");
    let sentinel = dir.join("it-was-run");
    let runtime = armed_runtime(&sentinel);
    let image = elf_with(
        b"\x41\x49\x02",
        &runtime,
        Some("zsync|https://example.org/x.zsync"),
        &plain_squashfs(Compressor::Zstd),
    );
    let path = write(&dir, "armed.AppImage", &image);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

    // control: the fixture is armed, and when run, it leaves the sentinel (it is the test's own harmless bytes)
    if cfg!(target_arch = "x86_64") {
        assert!(output_of(&mut Command::new(&path)).status.success());
        assert!(exists(&sentinel), "the fixture is not armed");
        fs::remove_file(&sentinel).unwrap();
    }

    let info = read_with(READER.as_ref(), &path, &limits());
    assert!(info.unread.is_none(), "{:?}", info.unread);
    assert_eq!(info.name, "Harmless App");
    assert_eq!(
        info.update_info.as_deref(),
        Some("zsync|https://example.org/x.zsync")
    );
    assert!(info.icon.is_some());
    assert!(!exists(&sentinel), "the file was run");

    // the ones that are not read are not run either: type 1, DwarFS, an unknown compression
    for (name, magic, squashfs) in [
        ("type1", b"\x41\x49\x01", plain_squashfs(Compressor::Gzip)),
        ("dwarfs", b"\x41\x49\x02", {
            let mut d = b"DWARFS".to_vec();
            d.resize(4096, 0);
            d
        }),
        ("lzo", b"\x41\x49\x02", {
            let mut s = plain_squashfs(Compressor::Gzip);
            s[20] = 3;
            s
        }),
    ] {
        let path = write(
            &dir,
            &format!("{name}.AppImage"),
            &elf_with(magic, &runtime, None, &squashfs),
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let info = read_with(READER.as_ref(), &path, &limits());
        let why = info.unread.as_ref().unwrap_or_else(|| panic!("{name} was read"));
        println!("{name}: {why}");
        assert_eq!(info.name, name, "the file's name, without the extension");
        assert!(info.icon.is_none());
        assert!(!exists(&sentinel), "{name}: the file was run");
    }
}

#[test]
fn without_a_reader_the_file_is_not_read_and_not_run() {
    let dir = scratch("noreader");
    let sentinel = dir.join("it-was-run");
    let path = write(
        &dir,
        "My Tool.AppImage",
        &elf_with(
            b"\x41\x49\x02",
            &armed_runtime(&sentinel),
            None,
            &plain_squashfs(Compressor::Gzip),
        ),
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    let info = read_with(&dir.join("no-such-reader"), &path, &limits());
    assert!(matches!(info.unread, Some(Error::NoReader)));
    assert_eq!(info.name, "My Tool");
    assert!(!exists(&sentinel));
    // not an AppImage at all, and a folder
    let info = read_with(READER.as_ref(), &write(&dir, "notes.txt", b"hello"), &limits());
    assert!(
        matches!(info.unread, Some(Error::NotAppImage)),
        "{:?}",
        info.unread
    );
    assert!(matches!(
        read_with(READER.as_ref(), &dir, &limits()).unread,
        Some(Error::NotAppImage)
    ));
    // `read` looks for the reader beside the test program, where there is none: it fails closed
    assert!(matches!(read(&path).unread, Some(Error::NoReader)));
}

#[test]
fn a_hundred_megabyte_image_through_the_sandbox() {
    let mut w = writer(Compressor::Zstd);
    file(&mut w, "/harmless.desktop", DESKTOP.as_bytes());
    file(&mut w, "/harmless.png", &png(1, 1));
    big_file(
        &mut w,
        "/usr/bin/payload",
        std::io::Read::take(Noise(0x1234_5678_9abc_def1), 100 << 20),
    );
    let path = write(&scratch("hundred-sandbox"), "big.AppImage", &appimage(&finish(w)));
    let started = Instant::now();
    let info = read_with(READER.as_ref(), &path, &limits());
    println!("100 MiB image in the sandbox: {:?}", started.elapsed());
    assert!(info.unread.is_none(), "{:?}", info.unread);
    assert!(started.elapsed() < Duration::from_secs(10));
    std::io::stdout().flush().unwrap();
}

#[test]
fn an_svg_icon_is_drawn_inside_the_sandbox_and_a_fifo_is_not_opened() {
    let dir = scratch("svg-sandbox");
    let mut w = writer(Compressor::Gzip);
    file(&mut w, "/harmless.desktop", DESKTOP.as_bytes());
    file(
        &mut w,
        "/harmless.svg",
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#c00"/></svg>"##,
    );
    let path = write(&dir, "svg.AppImage", &appimage(&finish(w)));
    let info = read_with(READER.as_ref(), &path, &limits());
    assert!(info.unread.is_none(), "{:?}", info.unread);
    assert!(
        info.icon.as_deref().is_some_and(|p| p.starts_with(b"\x89PNG")),
        "{:?}",
        info.icon_note
    );

    let fifo = dir.join("fifo");
    assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let started = Instant::now();
    let info = read_with(READER.as_ref(), &fifo, &limits());
    assert!(matches!(info.unread, Some(Error::NotAppImage)));
    assert!(started.elapsed() < Duration::from_secs(2));
}
