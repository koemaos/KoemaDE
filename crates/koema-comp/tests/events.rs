//! The socket's event stream: a connection asks for `events`, gets the whole
//! state, and then a line for each thing that changes. With the real Koema Comp and no screen.

mod common;

use std::{
    io::{ErrorKind, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
};

use common::*;
use koema_comp::query::{Connection, MAX_SUBSCRIBERS, answer};
use serde_json::{Value, json};

/// A client's end of a connection that asked for `events`, and the reply to that.
fn subscribe(koema_comp: &mut Headless) -> (UnixStream, Value) {
    let (mut client, server) = UnixStream::pair().unwrap();
    client.write_all(b"{\"query\":\"events\"}\n").unwrap();
    let mut connection = Connection::new(server).unwrap();
    assert!(!connection.readable(&mut koema_comp.state), "it is read no more");
    client.set_nonblocking(true).unwrap();
    let mut reply = lines(&mut client);
    assert_eq!(reply.len(), 1, "{reply:?}");
    assert_eq!(reply[0]["version"], 1);
    (client, reply.remove(0))
}

/// The whole lines that reached `client` and were not read yet.
fn lines(client: &mut UnixStream) -> Vec<Value> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 65536];
    loop {
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(bytes.is_empty() || bytes.ends_with(b"\n"), "whole lines");
    let lines = bytes.split(|&b| b == b'\n').filter(|line| !line.is_empty());
    lines.map(|line| serde_json::from_slice(line).unwrap()).collect()
}

/// After a dispatch, each event that reached `client`, as its kind and the number of what it is
/// about; every one has the version.
fn events(koema_comp: &mut Headless, client: &mut UnixStream) -> Vec<String> {
    koema_comp.dispatch();
    let told = lines(client).into_iter().map(|event| {
        assert_eq!(event["version"], 1, "{event}");
        let kind = event["event"].as_str().expect("an event").to_owned();
        let about = match kind.as_str() {
            "workspace" => &event["workspace"]["id"],
            "window" => &event["window"]["id"],
            "focus" => &event["window"],
            "config-reloaded" => return kind,
            _ => &event["id"],
        };
        format!("{kind} {about}")
    });
    told.collect()
}

fn ok(koema_comp: &mut Headless, request: &str) -> Value {
    let reply: Value = serde_json::from_slice(&answer(&mut koema_comp.state, request.as_bytes())).unwrap();
    assert_eq!(reply["error"], Value::Null, "{request}");
    reply["ok"].clone()
}

fn areas(koema_comp: &Headless) -> Vec<u64> {
    let list = &koema_comp.state.workspaces[&koema_comp.output].list;
    list.iter().map(|workspace| workspace.id.number()).collect()
}

#[test]
fn the_reply_is_the_whole_state_and_each_change_is_one_line_in_order() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(300, 200);
    let na = koema_comp.window(&a).number();
    let first = areas(&koema_comp)[0];
    let (mut client, reply) = subscribe(&mut koema_comp);
    assert_eq!(
        reply["ok"],
        json!({
            "workspaces": ok(&mut koema_comp, r#"{"query":"workspaces"}"#),
            "windows": ok(&mut koema_comp, r#"{"query":"windows"}"#),
            "focus": {"window": na, "workspace": first},
        })
    );
    assert_eq!(events(&mut koema_comp, &mut client), [""; 0], "nothing happened");

    // a window opens, and takes the focus
    let mut b = koema_comp.open_app(300, 200);
    let nb = koema_comp.window(&b).number();
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [format!("window {nb}"), format!("focus {nb}")]
    );

    // its title
    b.toplevel.set_title("Outro".into());
    koema_comp.roundtrip(&mut b.client);
    koema_comp.dispatch();
    let told = lines(&mut client);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (&told[0]["event"], &told[0]["window"]["title"]),
        (&json!("window"), &json!("Outro"))
    );
    assert_eq!(
        told[0]["window"],
        ok(&mut koema_comp, r#"{"query":"windows"}"#)[1],
        "the whole object"
    );

    // the focus alone is one line, not a change of the two windows
    ok(
        &mut koema_comp,
        &format!(r#"{{"command":"focus-window","window":{na}}}"#),
    );
    let told = {
        koema_comp.dispatch();
        lines(&mut client)
    };
    assert_eq!(
        told,
        [json!({"version": 1, "event": "focus", "window": na, "workspace": first})]
    );

    // Tiling: the Área de Trabalho, and each window that entered the layout
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [
            format!("workspace {first}"),
            format!("window {na}"),
            format!("window {nb}")
        ]
    );
    ok(&mut koema_comp, r#"{"command":"next-tiling-layout"}"#);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [format!("workspace {first}")]
    );
    ok(&mut koema_comp, r#"{"command":"stack-all"}"#);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [format!("workspace {first}")]
    );

    // another Área de Trabalho is made and shown: both change, and no window has the focus
    ok(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    let second = areas(&koema_comp)[1];
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [
            format!("workspace {first}"),
            format!("workspace {second}"),
            "focus null".into()
        ]
    );
    ok(
        &mut koema_comp,
        &format!(r#"{{"command":"focus-workspace","workspace":{first}}}"#),
    );
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [
            format!("workspace {first}"),
            format!("workspace {second}"),
            format!("focus {na}")
        ]
    );
    ok(
        &mut koema_comp,
        &format!(r#"{{"command":"remove-workspace","workspace":{second}}}"#),
    );
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [format!("workspace-removed {second}")]
    );

    // a window that had no focus closes: the layout it leaves, then the window
    b.toplevel.destroy();
    b.surface.destroy();
    koema_comp.roundtrip(&mut b.client);
    koema_comp.sync(&mut [&mut a]);
    let told = events(&mut koema_comp, &mut client);
    assert_eq!(
        told,
        [format!("workspace {first}"), format!("window-closed {nb}")]
    );

    // the file is read again
    koema_comp.configure("events-reload", "[tiling]\ngap = 3\n");
    let told = events(&mut koema_comp, &mut client);
    assert_eq!(told, ["config-reloaded"]);
}

#[test]
fn a_subscriber_starts_from_the_state_the_others_have_and_none_misses_what_came_before() {
    let mut koema_comp = Headless::new();
    let first = areas(&koema_comp)[0];
    let (mut a, _) = subscribe(&mut koema_comp);
    // a command and a subscription between two dispatches
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    let (mut b, reply) = subscribe(&mut koema_comp);
    assert_eq!(
        reply["ok"]["workspaces"][0]["mode"], "tiling",
        "in the state it starts from"
    );
    assert_eq!(
        events(&mut koema_comp, &mut a),
        [format!("workspace {first}")],
        "told once"
    );
    assert_eq!(events(&mut koema_comp, &mut b), [""; 0], "and not again");
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(events(&mut koema_comp, &mut a), [format!("workspace {first}")]);
    assert_eq!(lines(&mut b).len(), 1, "both hear what comes after");
}

#[test]
fn a_still_screen_stays_still_and_silent_with_a_subscriber() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(300, 200);
    koema_comp.sync(&mut [&mut a]);
    let (mut client, _) = subscribe(&mut koema_comp);
    koema_comp.state.redraw_queued = false;
    // what runs after each turn of the loop, with nothing new from any client
    for _ in 0..5 {
        koema_comp.state.after_dispatch();
        assert_eq!(lines(&mut client), [json!(null); 0]);
    }
    assert!(!koema_comp.state.redraw_queued);
    assert_eq!(koema_comp.state.events.subscribers(), 1);
}

#[test]
fn a_subscriber_that_stops_reading_is_closed_alone_and_starts_again_from_the_whole_state() {
    let mut koema_comp = Headless::new();
    let (deaf, _) = subscribe(&mut koema_comp);
    let (mut hearing, _) = subscribe(&mut koema_comp);
    let mut heard = 0;
    for turn in 0.. {
        ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
        heard += events(&mut koema_comp, &mut hearing).len();
        assert_eq!(heard, turn + 1, "the one that reads misses none");
        if koema_comp.state.events.subscribers() == 1 {
            break;
        }
        assert!(turn < 100_000, "the one that does not read is never closed");
    }
    drop(deaf);
    let (_again, reply) = subscribe(&mut koema_comp);
    assert_eq!(
        reply["ok"]["workspaces"],
        ok(&mut koema_comp, r#"{"query":"workspaces"}"#)
    );
    assert_eq!(koema_comp.state.events.subscribers(), 2);
}

#[test]
fn the_ninth_subscriber_is_refused_until_one_goes_and_one_that_only_stopped_writing_stays() {
    let mut koema_comp = Headless::new();
    let first = areas(&koema_comp)[0];
    let mut clients: Vec<UnixStream> = (0..MAX_SUBSCRIBERS)
        .map(|_| subscribe(&mut koema_comp).0)
        .collect();
    let (_refused, reply) = subscribe(&mut koema_comp);
    assert_eq!(reply["error"], "there are already 8 subscribers of the events");
    assert_eq!(reply["ok"], Value::Null);
    // a query is still answered
    assert!(ok(&mut koema_comp, r#"{"query":"workspaces"}"#).is_array());

    // one that says it will write no more is still there, and hears
    clients[0].shutdown(Shutdown::Write).unwrap();
    let (_refused, reply) = subscribe(&mut koema_comp);
    assert!(reply["error"].is_string(), "{reply}");
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(
        events(&mut koema_comp, &mut clients[0]),
        [format!("workspace {first}")]
    );

    // one goes away: its place is free at once
    clients.pop();
    let (mut ninth, reply) = subscribe(&mut koema_comp);
    assert!(reply["ok"].is_object(), "{reply}");
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(
        events(&mut koema_comp, &mut ninth),
        [format!("workspace {first}")]
    );
    assert_eq!(koema_comp.state.events.subscribers(), MAX_SUBSCRIBERS);
}

#[test]
fn a_subscriber_that_went_away_is_forgotten_at_the_next_event_and_koema_comp_goes_on() {
    let mut koema_comp = Headless::new();
    let first = areas(&koema_comp)[0];
    let (gone, _) = subscribe(&mut koema_comp);
    let (mut stays, _) = subscribe(&mut koema_comp);
    drop(gone);
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(
        events(&mut koema_comp, &mut stays),
        [format!("workspace {first}")]
    );
    assert_eq!(koema_comp.state.events.subscribers(), 1);
    drop(stays);
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.events.subscribers(), 0);
    assert!(ok(&mut koema_comp, r#"{"query":"workspaces"}"#).is_array());
}

/// The framing lets the last request come without its newline before the client stops writing.
#[test]
fn a_last_line_without_its_newline_subscribes_too() {
    let mut koema_comp = Headless::new();
    let first = areas(&koema_comp)[0];
    let (mut client, server) = UnixStream::pair().unwrap();
    client.write_all(b"{\"query\":\"events\"}").unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    assert!(!Connection::new(server).unwrap().readable(&mut koema_comp.state));
    client.set_nonblocking(true).unwrap();
    let reply = lines(&mut client);
    assert!(reply[0]["ok"]["workspaces"].is_array(), "{reply:?}");
    assert_eq!(koema_comp.state.events.subscribers(), 1);
    ok(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(
        events(&mut koema_comp, &mut client),
        [format!("workspace {first}")]
    );
}

#[test]
fn the_windows_of_an_area_that_is_removed_are_told_with_their_new_area() {
    let mut koema_comp = Headless::new();
    let first = areas(&koema_comp)[0];
    ok(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    let second = areas(&koema_comp)[1];
    let a = koema_comp.open_app(300, 200);
    let na = koema_comp.window(&a).number();
    let (mut client, _) = subscribe(&mut koema_comp);
    ok(&mut koema_comp, r#"{"command":"remove-workspace"}"#);
    koema_comp.dispatch();
    let told = lines(&mut client);
    let kinds: Vec<&str> = told
        .iter()
        .map(|event| event["event"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["workspace", "window", "focus", "workspace-removed"],
        "{told:?}"
    );
    let window = told.iter().find(|event| event["event"] == "window").unwrap();
    assert_eq!(
        (&window["window"]["id"], &window["window"]["workspace"]),
        (&na.into(), &first.into())
    );
    assert_eq!(told.last().unwrap()["id"], second);
}

#[test]
fn a_held_mouse_button_is_not_a_change_of_focus() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(300, 200);
    koema_comp.place(&a, 100, 100);
    koema_comp.sync(&mut [&mut a]);
    koema_comp.motion(150.0, 150.0);
    let (mut client, _) = subscribe(&mut koema_comp);
    // while the button is down the pointer is grabbed, and the shortcuts' Área is not asked
    koema_comp.press(0x110);
    assert_eq!(events(&mut koema_comp, &mut client), [""; 0]);
    koema_comp.release(0x110);
    assert_eq!(events(&mut koema_comp, &mut client), [""; 0]);
}
