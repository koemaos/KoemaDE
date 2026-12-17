//! The canal de consultas: what Koema Comp answers to a JSON line, and how a connection copes with
//! clients that send garbage, too much or never read. The socket itself is in `query_socket.rs`.

mod common;

use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

use common::Headless;
use koema_comp::{
    arrangement::Connected,
    query::{Connection, InputDevices, answer},
    workspaces::WindowMode,
};
use serde_json::{Value, json};
use smithay::{
    output::{Mode, PhysicalProperties, Subpixel},
    utils::Transform,
};

fn ask(koema_comp: &mut Headless, request: &str) -> Value {
    let reply = answer(&mut koema_comp.state, request.as_bytes());
    assert!(reply.ends_with(b"\n"), "one line");
    assert_eq!(reply.iter().filter(|&&b| b == b'\n').count(), 1, "one line");
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(reply["version"], 1);
    reply
}

fn ok(koema_comp: &mut Headless, query: &str) -> Value {
    let reply = ask(koema_comp, &format!(r#"{{"query":"{query}"}}"#));
    assert_eq!(reply["error"], Value::Null, "{reply}");
    reply["ok"].clone()
}

fn error(koema_comp: &mut Headless, request: &str) -> String {
    let reply = ask(koema_comp, request);
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    reply["error"].as_str().expect("an error message").to_owned()
}

#[test]
fn an_unknown_query_or_a_request_that_is_not_one_gets_a_clear_error() {
    let mut koema_comp = Headless::new();
    assert_eq!(
        error(&mut koema_comp, r#"{"query":"nope"}"#),
        r#"unknown query "nope""#
    );
    // no query that changes anything exists
    assert_eq!(
        error(&mut koema_comp, r#"{"query":"set-outputs"}"#),
        r#"unknown query "set-outputs""#
    );
    assert!(error(&mut koema_comp, "garbage\0\u{7f}").starts_with("the request is not JSON"));
    assert_eq!(
        error(&mut koema_comp, r#"{"outputs":1}"#),
        r#"the request has no "query""#
    );
    assert_eq!(error(&mut koema_comp, "[1, 2]"), r#"the request has no "query""#);
}

#[test]
fn the_session_says_the_mode_in_use_and_the_modifier_of_the_shortcuts() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(koema_comp::Modifier::Super);
    assert_eq!(
        ok(&mut koema_comp, "session"),
        json!({"mode": "real-session", "modifier": "super"})
    );
    koema_comp.state.window_mode = true;
    koema_comp.state.set_modifier(koema_comp::Modifier::Alt);
    assert_eq!(
        ok(&mut koema_comp, "session"),
        json!({"mode": "window", "modifier": "alt"})
    );
}

#[test]
fn the_outputs_are_those_plugged_in_at_the_moment_of_the_question() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_monitor("b", (1920, 1080));
    let outputs = ok(&mut koema_comp, "outputs");
    assert_eq!(
        outputs,
        json!([
            {
                "connector": "headless-0",
                "make": "Koema",
                "model": "Headless",
                "serial": "0",
                "id": {"make": "Koema", "model": "Headless", "serial": "0"},
                "enabled": true,
                "modes": [{"width": 1280, "height": 720, "refresh_mhz": 60000, "preferred": true}],
                "current_mode": 0,
                "logical": {"x": 0, "y": 0, "width": 1280, "height": 720},
                "scale": 1.0,
            },
            {
                "connector": "headless-b",
                "make": "Koema",
                "model": "Headless",
                "serial": "b",
                "id": {"make": "Koema", "model": "Headless", "serial": "b"},
                "enabled": true,
                "modes": [{"width": 1920, "height": 1080, "refresh_mhz": 60000, "preferred": true}],
                "current_mode": 0,
                "logical": {"x": 1280, "y": 0, "width": 1920, "height": 1080},
                "scale": 1.0,
            },
        ])
    );

    koema_comp.state.remove_output(&second);
    let outputs = ok(&mut koema_comp, "outputs");
    let connectors: Vec<&str> = outputs
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["connector"].as_str().unwrap())
        .collect();
    assert_eq!(connectors, ["headless-0"]);
}

fn mode(width: i32, height: i32, hz: i32) -> Mode {
    Mode {
        size: (width, height).into(),
        refresh: hz * 1000,
    }
}

fn connected(name: &str, serial: &str, modes: Vec<Mode>) -> Connected {
    Connected {
        name: name.into(),
        properties: PhysicalProperties {
            size: (600, 340).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Plugged".into(),
            serial_number: serial.into(),
        },
        modes,
        preferred: 0,
    }
}

#[test]
fn a_monitor_plugged_in_but_off_is_listed_with_every_mode_it_offers() {
    // the real session's glue found two monitors and turned on only DP-1, in its second mode
    let mut koema_comp = Headless::new();
    let headless = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless);
    let dp = connected(
        "DP-1",
        "D1",
        vec![mode(2560, 1440, 60), mode(1920, 1080, 60), mode(1920, 1080, 75)],
    );
    let hdmi = connected("HDMI-A-1", "", vec![mode(1920, 1080, 60)]);
    koema_comp.state.set_connected(vec![dp.clone(), hdmi]);
    koema_comp.state.add_output(
        dp.name.clone(),
        dp.properties.clone(),
        dp.modes[1],
        Transform::Normal,
    );

    let outputs = ok(&mut koema_comp, "outputs");
    let outputs = outputs.as_array().unwrap();
    assert_eq!(outputs.len(), 2);
    let (dp, hdmi) = (&outputs[0], &outputs[1]);

    assert_eq!(dp["enabled"], true);
    assert_eq!(
        dp["id"],
        json!({"make": "Koema", "model": "Plugged", "serial": "D1"})
    );
    assert_eq!(
        dp["modes"],
        json!([
            {"width": 2560, "height": 1440, "refresh_mhz": 60000, "preferred": true},
            {"width": 1920, "height": 1080, "refresh_mhz": 60000, "preferred": false},
            {"width": 1920, "height": 1080, "refresh_mhz": 75000, "preferred": false},
        ])
    );
    assert_eq!(dp["current_mode"], 1);
    assert_eq!(dp["logical"]["width"], 1920);

    // with no serial number, the connector is its identity
    assert_eq!(hdmi["connector"], "HDMI-A-1");
    assert_eq!(hdmi["id"], json!({"connector": "HDMI-A-1"}));
    assert_eq!(hdmi["serial"], "");
    assert_eq!(hdmi["enabled"], false);
    assert_eq!(hdmi["modes"].as_array().unwrap().len(), 1);
    assert_eq!(hdmi["current_mode"], Value::Null);
    assert_eq!(hdmi["logical"], Value::Null);
    assert_eq!(hdmi["scale"], Value::Null);
}

#[test]
fn the_keyboard_answers_the_layouts_in_force_and_the_active_one() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("query-keyboard");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.load_config(&dir);

    let keyboard = ok(&mut koema_comp, "keyboard");
    assert_eq!(keyboard["active"], 0);
    let layouts = keyboard["layouts"].as_array().unwrap();
    assert_eq!(layouts.len(), 2);
    assert_eq!(
        (&layouts[0]["layout"], &layouts[0]["variant"]),
        (&json!("br"), &json!("abnt2"))
    );
    assert!(
        layouts[0]["name"]
            .as_str()
            .unwrap()
            .starts_with("Portuguese (Brazil")
    );
    assert_eq!(
        (&layouts[1]["layout"], &layouts[1]["variant"]),
        (&json!("us"), &json!(""))
    );
    assert_eq!(layouts[1]["name"], "English (US)");

    koema_comp.state.switch_layout();
    assert_eq!(ok(&mut koema_comp, "keyboard")["active"], 1);
}

#[test]
fn the_input_devices_are_unknown_until_koema_comp_counts_them() {
    let mut koema_comp = Headless::new();
    assert_eq!(ok(&mut koema_comp, "input-devices"), Value::Null);
    koema_comp.state.input_devices = Some(InputDevices {
        keyboards: 1,
        mice: 2,
        touchpads: 0,
    });
    assert_eq!(
        ok(&mut koema_comp, "input-devices"),
        json!({"keyboards": 1, "mice": 2, "touchpads": 0})
    );
}

/// A client on one end, Koema Comp's connection on the other.
fn pair() -> (UnixStream, Connection) {
    let (client, server) = UnixStream::pair().unwrap();
    (client, Connection::new(server).unwrap())
}

fn read_lines(client: &mut UnixStream) -> Vec<Value> {
    client.set_nonblocking(true).unwrap();
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => panic!("{e}"),
        }
    }
    bytes
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect()
}

#[test]
fn garbage_gets_an_error_and_the_connection_stays_usable() {
    let mut koema_comp = Headless::new();
    let (mut client, mut connection) = pair();
    client
        .write_all(b"not json\n{\"query\":\"session\"}\n{\"query\":\"inp")
        .unwrap();
    assert!(connection.readable(&mut koema_comp.state));
    let replies = read_lines(&mut client);
    assert_eq!(replies.len(), 2, "the half request waits for its end");
    assert!(replies[0]["error"].is_string());
    assert_eq!(replies[1]["ok"]["mode"], "real-session");

    client.write_all(b"ut-devices\"}\n").unwrap();
    assert!(connection.readable(&mut koema_comp.state));
    assert_eq!(read_lines(&mut client)[0]["ok"], Value::Null);
}

#[test]
fn a_request_without_its_newline_is_answered_when_the_client_stops_writing() {
    let mut koema_comp = Headless::new();
    let (mut client, mut connection) = pair();
    client.write_all(b"{\"query\":\"session\"}").unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(!connection.readable(&mut koema_comp.state), "closed at the end");
    assert_eq!(read_lines(&mut client)[0]["ok"]["mode"], "real-session");
}

#[test]
fn a_huge_message_is_refused_and_the_connection_closed() {
    let mut koema_comp = Headless::new();
    let (mut client, mut connection) = pair();
    client.set_nonblocking(true).unwrap();
    let huge = vec![b'x'; 100 * 1024];
    let mut sent = 0;
    // what the socket buffer holds at a time, as Koema Comp would be woken for it
    let open = (0..1000).all(|_| {
        match client.write(&huge[sent..]) {
            Ok(n) => sent += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("{e}"),
        }
        connection.readable(&mut koema_comp.state)
    });
    assert!(!open);
    let replies = read_lines(&mut client);
    assert_eq!(replies.len(), 1);
    assert!(replies[0]["error"].as_str().unwrap().contains("longer than"));
}

#[test]
fn a_client_that_never_reads_is_dropped_without_blocking_koema_comp() {
    let mut koema_comp = Headless::new();
    let (client, mut connection) = pair();
    client.set_nonblocking(true).unwrap();
    let request = b"{\"query\":\"outputs\"}\n".repeat(64);
    for _ in 0..10_000 {
        let _ = (&client).write(&request);
        if !connection.readable(&mut koema_comp.state) {
            return;
        }
    }
    panic!("Koema Comp kept writing to a client that never reads");
}

#[test]
fn a_client_that_goes_away_closes_its_connection() {
    let mut koema_comp = Headless::new();
    let (client, mut connection) = pair();
    assert!(connection.readable(&mut koema_comp.state), "nothing yet");
    drop(client);
    assert!(!connection.readable(&mut koema_comp.state));
}

#[test]
fn a_command_changes_the_state_and_one_that_is_not_a_command_gets_a_clear_error() {
    let mut koema_comp = Headless::new();
    let mode = |koema_comp: &Headless| {
        let workspaces = &koema_comp.state.workspaces[&koema_comp.output];
        workspaces.list[workspaces.visible].mode
    };
    assert_eq!(mode(&koema_comp), WindowMode::Floating);
    let reply = ask(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(reply, json!({"version": 1, "ok": null}));
    assert_eq!(mode(&koema_comp), WindowMode::Tiling);
    assert_eq!(
        ask(&mut koema_comp, r#"{"command":"toggle-tiling"}"#)["error"],
        Value::Null
    );
    assert_eq!(mode(&koema_comp), WindowMode::Floating);

    assert_eq!(
        error(&mut koema_comp, r#"{"command":"nope"}"#),
        r#"unknown command "nope""#
    );
    // the name of the action in the file is not the command's
    assert_eq!(
        error(&mut koema_comp, r#"{"command":"toggle_tiling"}"#),
        r#"unknown command "toggle_tiling""#
    );
    assert_eq!(
        error(&mut koema_comp, r#"{"command":7}"#),
        r#"the "command" is not a string"#
    );
    // a query is not run as a command, nor a command as a query, nor both at once
    assert_eq!(
        error(&mut koema_comp, r#"{"command":"session"}"#),
        r#"unknown command "session""#
    );
    assert_eq!(
        error(&mut koema_comp, r#"{"query":"toggle-tiling"}"#),
        r#"unknown query "toggle-tiling""#
    );
    assert_eq!(
        error(
            &mut koema_comp,
            r#"{"query":"session","command":"toggle-tiling"}"#
        ),
        r#"the request has both "query" and "command""#
    );
    assert_eq!(
        mode(&koema_comp),
        WindowMode::Floating,
        "none of them changed anything"
    );
}

#[test]
fn a_command_with_nothing_to_act_on_is_ok() {
    // no monitor, so no Área de Trabalho to put in Tiling
    let display = smithay::reexports::wayland_server::Display::<koema_comp::State>::new().unwrap();
    let mut state = koema_comp::State::new(&display.handle());
    let reply = answer(&mut state, br#"{"command":"toggle-tiling"}"#);
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(reply, json!({"version": 1, "ok": null}));
}
