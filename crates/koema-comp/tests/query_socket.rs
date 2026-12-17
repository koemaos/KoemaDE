//! The canal de consultas' socket: where it is, who can open it, the variable that tells the
//! programs Koema Comp starts, and a question asked through it. Its own test binary, because it
//! changes the process environment.

use std::{
    io::{Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::PathBuf,
    time::{Duration, Instant},
};

use koema_comp::State;
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};

#[test]
fn the_socket_is_the_users_own_and_its_path_is_in_the_environment_of_koema_comps_children() {
    let runtime_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("query-runtime");
    let _ = std::fs::remove_dir_all(&runtime_dir);
    std::fs::create_dir_all(&runtime_dir).unwrap();

    // the layout codes when the file names none: xkbcommon's own default is not known, and the
    // `us` Koema Comp falls back to is
    let first_layout = |state: &mut State| {
        let reply = koema_comp::query::answer(state, br#"{"query":"keyboard"}"#);
        let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
        reply["ok"]["layouts"][0].clone()
    };
    let display: Display<State> = Display::new().unwrap();
    // SAFETY: the only test of this binary, so no other thread reads the environment
    unsafe { std::env::remove_var("XKB_DEFAULT_LAYOUT") };
    let default = first_layout(&mut State::new(&display.handle()));
    assert_eq!(default["layout"], serde_json::Value::Null);
    // SAFETY: as above
    unsafe { std::env::set_var("XKB_DEFAULT_LAYOUT", "s") };
    let fallen_back = first_layout(&mut State::new(&display.handle()));
    assert_eq!(fallen_back["layout"], "us");
    assert_eq!(fallen_back["name"], "English (US)");

    // SAFETY: as above
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &runtime_dir);
        std::env::set_var("WAYLAND_DISPLAY", "wayland-test");
        std::env::set_var("XKB_DEFAULT_LAYOUT", "br");
        std::env::set_var("XKB_DEFAULT_VARIANT", "abnt2");
    }

    let mut event_loop: EventLoop<State> = EventLoop::try_new().unwrap();
    let mut state = State::new(&display.handle());
    let socket = koema_comp::query::start(&event_loop.handle()).expect("the socket");

    let path = runtime_dir.join(format!("koema-comp.wayland-test.{}.sock", std::process::id()));
    assert_eq!(std::env::var_os("KOEMA_COMP_SOCKET"), Some(path.clone().into()));
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "only the user reads and writes it");

    // a program Koema Comp starts sees the variable
    let child = koema_comp::spawn::unblock_signals(
        std::process::Command::new("sh").args(["-c", "printf %s \"$KOEMA_COMP_SOCKET\""]),
    )
    .output()
    .unwrap();
    assert_eq!(child.stdout, path.as_os_str().as_encoded_bytes());

    // a question through the socket, with the XKB variables' layout, as the file names none
    let mut client = UnixStream::connect(&path).unwrap();
    client.write_all(b"{\"query\":\"keyboard\"}\n").unwrap();
    let mut reply = Vec::new();
    client.set_nonblocking(true).unwrap();
    for _ in 0..100 {
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut state)
            .unwrap();
        let mut chunk = [0; 4096];
        if let Ok(n) = client.read(&mut chunk) {
            reply.extend_from_slice(&chunk[..n]);
        }
        if reply.ends_with(b"\n") {
            break;
        }
    }
    let reply: serde_json::Value = serde_json::from_slice(&reply).expect("a reply");
    assert_eq!(reply["version"], 1);
    assert_eq!(reply["ok"]["layouts"][0]["layout"], "br");
    assert_eq!(reply["ok"]["layouts"][0]["variant"], "abnt2");

    // past the limit of open connections, a new one is closed at once
    let others: Vec<UnixStream> = (0..40).map(|_| UnixStream::connect(&path).unwrap()).collect();
    for _ in 0..5 {
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut state)
            .unwrap();
    }
    let mut last = others.last().unwrap();
    last.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(last.read(&mut [0; 16]).unwrap(), 0, "closed");
    // the first one still answers
    client.write_all(b"{\"query\":\"session\"}\n").unwrap();
    client.set_nonblocking(false).unwrap();
    client.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    let mut answered = false;
    for _ in 0..100 {
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut state)
            .unwrap();
        if client.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {
            answered = true;
            break;
        }
    }
    assert!(answered);

    // review, item 14: a connection that says nothing is closed after a while, so silent
    // clients never keep a new one out for good
    let mut silent = &others[0];
    silent.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(silent.read(&mut [0; 16]), Ok(0)) {
        assert!(Instant::now() < deadline, "a silent connection stays open");
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut state)
            .unwrap();
    }
    let mut new = UnixStream::connect(&path).unwrap();
    new.write_all(b"{\"query\":\"session\"}\n").unwrap();
    new.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    let mut answered = false;
    for _ in 0..100 {
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut state)
            .unwrap();
        if new.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {
            answered = true;
            break;
        }
    }
    assert!(
        answered,
        "a new connection is answered once the silent ones are closed"
    );

    // Koema Comp ending takes the file away
    drop(socket);
    assert!(!path.exists());

    // without a runtime directory there is no socket, and no variable inherited from another
    // Koema Comp to lead the children to it
    // SAFETY: as above
    unsafe { std::env::remove_var("XDG_RUNTIME_DIR") };
    assert!(koema_comp::query::start(&event_loop.handle()).is_none());
    assert_eq!(std::env::var_os("KOEMA_COMP_SOCKET"), None);
}
