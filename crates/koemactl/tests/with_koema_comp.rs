//! The real `koemactl` against a Koema Comp without a screen, through the real socket. One test,
//! because it changes the process environment.

use std::{
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

use koema_comp::{State, workspaces::WindowMode};
use smithay::{
    output::{Mode, PhysicalProperties, Subpixel},
    reexports::{calloop::EventLoop, wayland_server::Display},
    utils::Transform,
};

/// Runs `koemactl` with `args` while Koema Comp turns, and waits for it.
fn koemactl(
    event_loop: &mut EventLoop<State>,
    state: &mut State,
    socket: Option<&Path>,
    args: &[&str],
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_koemactl"));
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    match socket {
        Some(socket) => command.env("KOEMA_COMP_SOCKET", socket),
        None => command.env_remove("KOEMA_COMP_SOCKET"),
    };
    let mut child = command.spawn().unwrap();
    for _ in 0..1000 {
        event_loop
            .dispatch(Some(Duration::from_millis(10)), state)
            .unwrap();
        if child.try_wait().unwrap().is_some() {
            return child.wait_with_output().unwrap();
        }
    }
    panic!("koemactl {args:?} did not end");
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn koemactl_turns_tiling_on_and_off_and_says_what_it_cannot_do() {
    let runtime_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("koemactl-runtime");
    let _ = std::fs::remove_dir_all(&runtime_dir);
    std::fs::create_dir_all(&runtime_dir).unwrap();
    // SAFETY: the only test of this binary, so no other thread reads the environment
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &runtime_dir);
        std::env::set_var("WAYLAND_DISPLAY", "wayland-koemactl");
    }
    let display: Display<State> = Display::new().unwrap();
    let mut event_loop: EventLoop<State> = EventLoop::try_new().unwrap();
    let mut state = State::new(&display.handle());
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "1".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let output = state.add_output("headless-1".into(), properties, mode, Transform::Normal);
    let _socket = koema_comp::query::start(&event_loop.handle()).expect("the socket");
    let socket = PathBuf::from(std::env::var_os("KOEMA_COMP_SOCKET").unwrap());
    let area = |state: &State| {
        let workspaces = &state.workspaces[&output];
        workspaces.list[workspaces.visible].mode
    };

    // koemactl's list is Koema Comp's, name by name
    let mut listed: Vec<String> = koemactl::COMMANDS
        .iter()
        .map(|(name, ..)| (*name).into())
        .collect();
    let mut known = koema_comp::query::commands();
    listed.sort();
    known.sort();
    assert_eq!(listed, known);
    let (on_window, on_workspace) = koema_comp::query::commands_on();
    let sorted = |mut names: Vec<String>| {
        names.sort();
        names
    };
    let ours = |names: &[&str]| sorted(names.iter().map(|name| (*name).to_owned()).collect());
    assert_eq!(ours(koemactl::ON_WINDOW), sorted(on_window));
    assert_eq!(ours(koemactl::ON_WORKSPACE), sorted(on_workspace));

    // the queries print Koema Comp's answer; an Área de Trabalho goes by its number or its place
    let shown = |state: &State| {
        (
            state.workspaces[&output].visible,
            state.workspaces[&output].list.len(),
        )
    };
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["windows"]);
    assert_eq!((ran.status.code(), text(&ran.stdout)), (Some(0), "[]\n"));
    // in a session open since before Koema Comp was renamed, the variable has the name of then
    // SAFETY: the only test of this binary, so no other thread reads the environment
    unsafe { std::env::set_var("KOEMAWM_SOCKET", &socket) };
    let ran = koemactl(&mut event_loop, &mut state, None, &["windows"]);
    unsafe { std::env::remove_var("KOEMAWM_SOCKET") };
    assert_eq!((ran.status.code(), text(&ran.stdout)), (Some(0), "[]\n"));
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["new-workspace"]);
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!(shown(&state), (1, 2));
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["workspaces"]);
    let told: serde_json::Value = serde_json::from_slice(&ran.stdout).unwrap();
    assert_eq!(told[0]["output"], "headless-1");
    assert_eq!((&told[0]["index"], &told[1]["index"]), (&1.into(), &2.into()));
    assert_eq!(told[1]["shown"], true);
    let place = ["focus-workspace", "--workspace", "headless-1:1"];
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &place);
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!(shown(&state), (0, 2));
    // An argument and the Área de Trabalho of a hidden one, which stays hidden
    let hidden = ["set-tiling-layout", "grid", "--workspace", "headless-1:2"];
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &hidden);
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!(shown(&state), (0, 2));
    let layout = state.workspaces[&output].list[1].layout.as_ref();
    assert_eq!(layout.map(|layout| layout.name()), Some("grid"));
    let second = told[1]["id"].to_string();
    let number = ["remove-workspace", "--workspace", &second];
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &number);
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!(shown(&state), (0, 1));
    for (args, code, why) in [
        (
            &["focus-workspace", "--workspace", "headless-1:9"][..],
            1,
            "there is no workspace 9 on headless-1",
        ),
        (
            &["close-window", "--window", "999999"],
            1,
            r#""window": there is no window 999999"#,
        ),
        (
            &["toggle-tiling", "--window", "1"],
            2,
            "toggle-tiling does not take --window",
        ),
        (
            &["next-workspace", "--workspace", "1"],
            2,
            "next-workspace does not take --workspace",
        ),
        (
            &["close-window", "--window", "x"],
            2,
            r#"--window takes a number, and got "x""#,
        ),
        (&["close-window", "--window"], 2, "--window needs a value"),
        (
            &["focus-workspace", "--workspace", "x"],
            2,
            "takes a number or <monitor>:<place>",
        ),
        (
            &["focus-window"],
            2,
            "usage: koemactl focus-window --window <number>",
        ),
        (
            &["focus-workspace"],
            2,
            "usage: koemactl focus-workspace --workspace <number>",
        ),
        (&["windows", "all"], 2, "windows takes no arguments"),
    ] {
        let ran = koemactl(&mut event_loop, &mut state, Some(&socket), args);
        assert_eq!(ran.status.code(), Some(code), "{args:?}");
        assert!(text(&ran.stderr).contains(why), "{args:?}: {}", text(&ran.stderr));
    }
    assert_eq!(shown(&state), (0, 1), "none of them changed anything");

    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["set-tiling", "on"]);
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!(area(&state), WindowMode::Tiling);
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["set-tiling", "on"]);
    assert!(ran.status.success());
    assert_eq!(area(&state), WindowMode::Tiling, "on already");
    let layout = |state: &State| {
        let workspaces = &state.workspaces[&output];
        let layout = workspaces.list[workspaces.visible].layout.as_ref();
        layout.map(|layout| layout.name().to_owned())
    };
    let ran = koemactl(
        &mut event_loop,
        &mut state,
        Some(&socket),
        &["set-tiling-layout", "grid"],
    );
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!(layout(&state).as_deref(), Some("grid"));
    // Koema Comp's own refusal comes out as it wrote it
    let ran = koemactl(
        &mut event_loop,
        &mut state,
        Some(&socket),
        &["set-tiling-layout", "spiral"],
    );
    assert_eq!(ran.status.code(), Some(1));
    let said = text(&ran.stderr);
    assert!(
        said.contains(r#"unknown layout "spiral": bsp, columns"#),
        "{said}"
    );
    assert_eq!(layout(&state).as_deref(), Some("grid"));

    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["toggle-tiling"]);
    assert!(ran.status.success(), "{}", text(&ran.stderr));
    assert_eq!((text(&ran.stdout), text(&ran.stderr)), ("", ""), "nothing to say");
    assert_eq!(area(&state), WindowMode::Floating);
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["toggle-tiling"]);
    assert!(ran.status.success());
    assert_eq!(area(&state), WindowMode::Tiling);

    // the events: a line as soon as each comes, for as long as it is left running; a subscriber
    // is not closed for saying nothing, and takes none of the connections of the queries
    let mut child = Command::new(env!("CARGO_BIN_EXE_koemactl"))
        .arg("subscribe")
        .env("KOEMA_COMP_SOCKET", &socket)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (heard, lines) = std::sync::mpsc::channel::<String>();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let _ = heard.send(line);
        }
    });
    let mut turn = |state: &mut State, wait: Duration| {
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until {
            event_loop
                .dispatch(Some(Duration::from_millis(10)), state)
                .unwrap();
            state.after_dispatch();
            if let Ok(line) = lines.try_recv() {
                return Some(serde_json::from_str::<serde_json::Value>(&line).unwrap());
            }
        }
        None
    };
    let reply = turn(&mut state, Duration::from_secs(10)).expect("the whole state");
    assert_eq!(reply["ok"]["workspaces"][0]["mode"], "tiling");
    assert_eq!(
        turn(&mut state, Duration::from_millis(2500)),
        None,
        "nothing happened"
    );
    assert_eq!(state.events.subscribers(), 1, "still there after 2 s of silence");
    assert!(child.try_wait().unwrap().is_none(), "and koemactl still runs");
    koema_comp::query::answer(&mut state, br#"{"command":"toggle-tiling"}"#);
    let event = turn(&mut state, Duration::from_secs(10)).expect("the event");
    assert_eq!(
        (&event["event"], &event["workspace"]["mode"]),
        (&"workspace".into(), &"floating".into())
    );
    koema_comp::query::answer(&mut state, br#"{"command":"toggle-tiling"}"#);
    assert!(turn(&mut state, Duration::from_secs(10)).is_some());
    child.kill().unwrap();
    child.wait().unwrap();
    drop(turn);

    // what it cannot do: it says why, and leaves with an error
    let ran = koemactl(&mut event_loop, &mut state, Some(&socket), &["nope"]);
    assert_eq!(ran.status.code(), Some(2));
    assert!(
        text(&ran.stderr).contains(r#"unknown command "nope""#),
        "{}",
        text(&ran.stderr)
    );
    let ran = koemactl(
        &mut event_loop,
        &mut state,
        Some(&socket),
        &["toggle-tiling", "now"],
    );
    assert_eq!(ran.status.code(), Some(2));
    assert!(
        text(&ran.stderr).contains("takes no arguments"),
        "{}",
        text(&ran.stderr)
    );
    let ran = koemactl(&mut event_loop, &mut state, None, &["toggle-tiling"]);
    assert_eq!(ran.status.code(), Some(1));
    assert!(
        text(&ran.stderr).contains("KOEMA_COMP_SOCKET is not set"),
        "{}",
        text(&ran.stderr)
    );
    let gone = runtime_dir.join("no-such.sock");
    let ran = koemactl(&mut event_loop, &mut state, Some(&gone), &["toggle-tiling"]);
    assert_eq!(ran.status.code(), Some(1));
    assert!(
        text(&ran.stderr).contains("no-such.sock"),
        "{}",
        text(&ran.stderr)
    );
    assert_eq!(area(&state), WindowMode::Tiling, "none of them changed anything");

    for (args, why) in [
        (&["set-tiling"][..], "usage: koemactl set-tiling <on|off>"),
        (&["set-tiling", "maybe"], "takes on or off"),
        (&["set-tiling", "on", "now"], "takes one argument"),
        (
            &["set-tiling-layout"],
            "usage: koemactl set-tiling-layout <layout>",
        ),
    ] {
        let ran = koemactl(&mut event_loop, &mut state, Some(&socket), args);
        assert_eq!(ran.status.code(), Some(2), "{args:?}");
        assert!(text(&ran.stderr).contains(why), "{}", text(&ran.stderr));
    }
    assert_eq!(area(&state), WindowMode::Tiling, "nor these");

    // the help: with no words and when asked, without the socket, a line for each command
    for args in [&[][..], &["--help"], &["-h"]] {
        let ran = koemactl(&mut event_loop, &mut state, None, args);
        assert!(ran.status.success());
        let lines = 3 + koemactl::COMMANDS.len() + 2 + koemactl::QUERIES.len() + 1 + 5;
        assert!(text(&ran.stdout).contains(koemactl::SUBSCRIBE_ABOUT));
        assert_eq!(text(&ran.stdout).lines().count(), lines);
        for (name, about) in koemactl::QUERIES {
            assert!(text(&ran.stdout).contains(name) && text(&ran.stdout).contains(about));
        }
        for (name, _, about) in koemactl::COMMANDS {
            assert!(text(&ran.stdout).contains(name) && text(&ran.stdout).contains(about));
        }
    }

    // the documents name every command
    for document in ["docs/canal-de-consultas.md", "docs/manual.md"] {
        let path = format!("{}/../../{document}", env!("CARGO_MANIFEST_DIR"));
        let written = std::fs::read_to_string(path).unwrap();
        for (name, ..) in koemactl::COMMANDS {
            assert!(
                written.contains(&format!("`{name}`")),
                "{document} has no `{name}`"
            );
        }
    }
}
