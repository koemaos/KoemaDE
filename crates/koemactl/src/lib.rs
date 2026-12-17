//! `koemactl`: one line of words is one request to Koema Comp's socket, and its reply is printed.
//! The format is in `docs/canal-de-consultas.md`.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

use serde_json::{Value, json};

/// The format's version: a reply of another one is not read.
const VERSION: u64 = 1;
/// How long Koema Comp has to answer.
const WAIT: Duration = Duration::from_secs(5);

/// The word a command takes after its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Argument {
    None,
    /// `on` or `off`, sent as the key `on`.
    OnOff,
    /// A layout's name, sent as the key `layout`.
    Layout,
}

impl Argument {
    /// How the help writes it.
    const fn usage(self) -> &'static str {
        match self {
            Argument::None => "",
            Argument::OnOff => " <on|off>",
            Argument::Layout => " <layout>",
        }
    }
}

/// Every command, the word it takes and a line about it: the list Koema Comp accepts and
/// `koemactl --help` shows. A test keeps it equal to Koema Comp's (`koema_comp::query::commands`).
pub const COMMANDS: &[(&str, Argument, &str)] = {
    use Argument::{Layout, None, OnOff};
    &[
        (
            "toggle-tiling",
            None,
            "Turn Tiling on or off in the active Área de Trabalho.",
        ),
        (
            "set-tiling",
            OnOff,
            "Turn Tiling on, or off, in the active Área de Trabalho.",
        ),
        (
            "set-tiling-layout",
            Layout,
            "Give the active Área de Trabalho a layout, by its name in koema-comp.toml.",
        ),
        ("next-tiling-layout", None, "Go to the next layout."),
        ("previous-tiling-layout", None, "Go to the previous layout."),
        ("focus-left", None, "Focus the window to the left in the layout."),
        ("focus-down", None, "Focus the window below."),
        ("focus-up", None, "Focus the window above."),
        ("focus-right", None, "Focus the window to the right."),
        (
            "move-window-left",
            None,
            "Swap the focused window with the one to the left.",
        ),
        (
            "move-window-down",
            None,
            "Swap the focused window with the one below.",
        ),
        (
            "move-window-up",
            None,
            "Swap the focused window with the one above.",
        ),
        (
            "move-window-right",
            None,
            "Swap the focused window with the one to the right.",
        ),
        ("grow-horizontally", None, "Make the focused window wider."),
        ("shrink-horizontally", None, "Make the focused window narrower."),
        ("grow-vertically", None, "Make the focused window taller."),
        ("shrink-vertically", None, "Make the focused window shorter."),
        (
            "toggle-floating",
            None,
            "Take the focused window out of the layout, or put it back.",
        ),
        (
            "toggle-monocle",
            None,
            "Show the focused window alone over the whole area, or the layout again.",
        ),
        (
            "stack-left",
            None,
            "Stack the focused window on the one to the left, in a Pilha.",
        ),
        ("stack-down", None, "Stack the focused window on the one below."),
        ("stack-up", None, "Stack the focused window on the one above."),
        (
            "stack-right",
            None,
            "Stack the focused window on the one to the right.",
        ),
        ("unstack", None, "Take the focused window out of its Pilha."),
        (
            "unstack-all",
            None,
            "Undo every Pilha of the active Área de Trabalho.",
        ),
        (
            "stack-all",
            None,
            "Stack every window of the layout in one Pilha.",
        ),
        ("stack-next", None, "Show the next window of the Pilha."),
        ("stack-previous", None, "Show the previous window of the Pilha."),
        (
            "stack-move-next",
            None,
            "Move the shown window one place forward in its Pilha.",
        ),
        (
            "stack-move-previous",
            None,
            "Move the shown window one place back in its Pilha.",
        ),
        (
            "toggle-stack-new-windows",
            None,
            "Make new windows join the focused Pilha, or not.",
        ),
        ("close-window", None, "Ask the focused window to close."),
        ("maximize-window", None, "Maximise the focused window."),
        (
            "restore-window",
            None,
            "Take the focused window out of maximised.",
        ),
        ("unminimize-window", None, "Bring back the window minimised last."),
        (
            "show-desktop",
            None,
            "Minimise the windows in sight; again, bring them back.",
        ),
        (
            "window-to-left-monitor",
            None,
            "Send the focused window to the monitor on the left.",
        ),
        (
            "window-to-right-monitor",
            None,
            "Send the focused window to the monitor on the right.",
        ),
        ("new-workspace", None, "Make a new Área de Trabalho and go to it."),
        ("previous-workspace", None, "Go to the previous Área de Trabalho."),
        ("next-workspace", None, "Go to the next Área de Trabalho."),
        (
            "remove-workspace",
            None,
            "Remove the active Área de Trabalho; its windows go to the one beside it.",
        ),
        (
            "move-window-to-previous-workspace",
            None,
            "Take the focused window to the previous Área de Trabalho, and go with it.",
        ),
        (
            "move-window-to-next-workspace",
            None,
            "Take the focused window to the next Área de Trabalho, and go with it.",
        ),
        (
            "send-window-to-previous-workspace",
            None,
            "Send the focused window to the previous Área de Trabalho, and stay.",
        ),
        (
            "send-window-to-next-workspace",
            None,
            "Send the focused window to the next Área de Trabalho, and stay.",
        ),
        (
            "focus-window",
            None,
            "Give the focus to the window of --window, bringing its Área de Trabalho.",
        ),
        (
            "focus-workspace",
            None,
            "Go to the Área de Trabalho of --workspace.",
        ),
        (
            "power-off-monitors",
            None,
            "Turn every monitor off, until a key, a button or a movement.",
        ),
        ("power-on-monitors", None, "Turn the monitors on again."),
    ]
};

/// The commands that act on the window of `--window <number>` instead of the focused one, and
/// those that act on the Área de Trabalho of `--workspace`. A test keeps them equal to
/// Koema Comp's (`koema_comp::query::commands_on`).
pub const ON_WINDOW: &[&str] = &[
    "close-window",
    "maximize-window",
    "restore-window",
    "window-to-left-monitor",
    "window-to-right-monitor",
    "move-window-to-previous-workspace",
    "move-window-to-next-workspace",
    "send-window-to-previous-workspace",
    "send-window-to-next-workspace",
    "focus-window",
    "toggle-floating",
    "move-window-left",
    "move-window-down",
    "move-window-up",
    "move-window-right",
    "grow-horizontally",
    "shrink-horizontally",
    "grow-vertically",
    "shrink-vertically",
    "toggle-monocle",
    "stack-left",
    "stack-down",
    "stack-up",
    "stack-right",
    "unstack",
    "stack-next",
    "stack-previous",
    "stack-move-next",
    "stack-move-previous",
];
pub const ON_WORKSPACE: &[&str] = &[
    "remove-workspace",
    "focus-workspace",
    "toggle-tiling",
    "set-tiling",
    "set-tiling-layout",
    "next-tiling-layout",
    "previous-tiling-layout",
    "unstack-all",
    "stack-all",
    "toggle-stack-new-windows",
    "new-workspace",
];

/// The queries, whose answer is printed as JSON, and a line about each.
pub const QUERIES: &[(&str, &str)] = &[
    (
        "workspaces",
        "Print every Área de Trabalho, with its number, as JSON.",
    ),
    ("windows", "Print every window, with its number, as JSON."),
];

/// The event stream: the whole state, then a line for each change.
pub const SUBSCRIBE: &str = "subscribe";
pub const SUBSCRIBE_ABOUT: &str =
    "Print the whole state, then a line of JSON for each change, until stopped.";
const NO_SOCKET: &str = "KOEMA_COMP_SOCKET is not set: this is not a program Koema Comp started";

/// The request line of `command` with the words `given` after it, or what is wrong with them.
pub fn request(command: &str, given: &[String]) -> Result<Value, String> {
    if let Some((query, _)) = QUERIES.iter().find(|(name, _)| *name == command) {
        return match given.first() {
            Some(extra) => Err(format!("{query} takes no arguments, and got \"{extra}\"")),
            None => Ok(json!({ "query": query })),
        };
    }
    let Some((name, argument, _)) = COMMANDS.iter().find(|(name, ..)| *name == command) else {
        return Err(format!("unknown command \"{command}\"; see koemactl --help"));
    };
    let mut request = json!({ "command": name });
    // the window or the Área de Trabalho to act on, anywhere after the command
    let mut words = given.iter();
    let mut given = Vec::new();
    while let Some(word) = words.next() {
        let (key, takes) = match word.as_str() {
            "--window" => ("window", ON_WINDOW),
            "--workspace" => ("workspace", ON_WORKSPACE),
            _ => {
                given.push(word);
                continue;
            }
        };
        if !takes.contains(name) {
            return Err(format!("{name} does not take {word}"));
        }
        let value = words.next().ok_or_else(|| format!("{word} needs a value"))?;
        // an Área de Trabalho is also told by its monitor and its place there, which `run` asks
        // Koema Comp the number of
        let place = value.rsplit_once(':');
        let place = place.is_some_and(|(monitor, place)| !monitor.is_empty() && place.parse::<u64>().is_ok());
        request[key] = match value.parse::<u64>() {
            Ok(number) => number.into(),
            Err(_) if key == "workspace" && place => value.as_str().into(),
            Err(_) if key == "workspace" => {
                return Err(format!(
                    "{word} takes a number or <monitor>:<place>, and got \"{value}\""
                ));
            }
            Err(_) => return Err(format!("{word} takes a number, and got \"{value}\"")),
        };
    }
    for (command, key) in [("focus-window", "window"), ("focus-workspace", "workspace")] {
        if *name == command && request.get(key).is_none() {
            return Err(format!("usage: koemactl {name} --{key} <number>"));
        }
    }
    let takes = usize::from(*argument != Argument::None);
    if let Some(extra) = given.get(takes) {
        let what = if takes == 0 {
            "no arguments"
        } else {
            "one argument"
        };
        return Err(format!("{name} takes {what}, and got \"{extra}\""));
    }
    match (argument, given.first().map(|word| word.as_str())) {
        (Argument::None, _) => {}
        (_, None) => return Err(format!("usage: koemactl {name}{}", argument.usage())),
        (Argument::OnOff, Some("on")) => request["on"] = true.into(),
        (Argument::OnOff, Some("off")) => request["on"] = false.into(),
        (Argument::OnOff, Some(other)) => {
            return Err(format!("{name} takes on or off, and got \"{other}\""));
        }
        (Argument::Layout, Some(layout)) => request["layout"] = layout.into(),
    }
    Ok(request)
}

/// What `koemactl` does with `args` (its name left out) and Koema Comp's `socket`, the value of
/// `KOEMA_COMP_SOCKET`: what it prints goes to `out` and `err`, and its exit code is returned.
pub fn run(args: &[String], socket: Option<&Path>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let Some(command) = args
        .first()
        .filter(|first| !matches!(first.as_str(), "--help" | "-h"))
    else {
        let _ = writeln!(out, "Usage: koemactl <command> [argument]\n\nCommands:");
        for (name, argument, about) in COMMANDS {
            let _ = writeln!(out, "  {:<36}{about}", format!("{name}{}", argument.usage()));
        }
        let _ = writeln!(out, "\nQueries:");
        for (name, about) in QUERIES {
            let _ = writeln!(out, "  {name:<36}{about}");
        }
        let _ = writeln!(out, "  {SUBSCRIBE:<36}{SUBSCRIBE_ABOUT}");
        let _ = writeln!(
            out,
            "\n--window <number> makes these act on that window, not the focused one:\n  {}\n\
             --workspace <number>, or <monitor>:<place> as DP-1:2, tells the Área de Trabalho of:\n  {}",
            ON_WINDOW.join(", "),
            ON_WORKSPACE.join(", ")
        );
        return 0;
    };
    if command == SUBSCRIBE {
        if let Some(extra) = args.get(1) {
            let _ = writeln!(
                err,
                "koemactl: {SUBSCRIBE} takes no arguments, and got \"{extra}\""
            );
            return 2;
        }
        let Some(socket) = socket else {
            let _ = writeln!(err, "koemactl: {NO_SOCKET}");
            return 1;
        };
        return match subscribe(socket, out) {
            Ok(()) => 0,
            Err(error) => {
                let _ = writeln!(err, "koemactl: {error}");
                1
            }
        };
    }
    let mut request = match request(command, &args[1..]) {
        Ok(request) => request,
        Err(error) => {
            let _ = writeln!(err, "koemactl: {error}");
            return 2;
        }
    };
    let Some(socket) = socket else {
        let _ = writeln!(err, "koemactl: {NO_SOCKET}");
        return 1;
    };
    if let Some(place) = request["workspace"].as_str() {
        match workspace_at(socket, place) {
            Ok(number) => request["workspace"] = number,
            Err(error) => {
                let _ = writeln!(err, "koemactl: {error}");
                return 1;
            }
        }
    }
    match ask(socket, &request) {
        Ok(Value::Null) => 0,
        Ok(ok) => {
            let _ = writeln!(out, "{ok}");
            0
        }
        Err(error) => {
            let _ = writeln!(err, "koemactl: {error}");
            1
        }
    }
}

/// The number of the Área de Trabalho at `place`, a monitor's connector and a place there
/// counted from 1, as the rules of `koema-comp.toml` count.
fn workspace_at(socket: &Path, place: &str) -> Result<Value, String> {
    let (monitor, index) = place.rsplit_once(':').expect("checked by `request`");
    let mut workspaces = ask(socket, &json!({"query": "workspaces"}))?;
    let list = workspaces.as_array_mut().map(std::mem::take).unwrap_or_default();
    let found = list.into_iter().find(|workspace| {
        workspace["output"] == monitor && workspace["index"].as_u64() == index.parse().ok()
    });
    found
        .map(|mut workspace| workspace["id"].take())
        .ok_or_else(|| format!("there is no workspace {index} on {monitor}"))
}

/// Asks for the events and prints each line Koema Comp sends as it arrives, the reply with the
/// whole state first, until Koema Comp closes the connection or nobody reads `out`.
fn subscribe(socket: &Path, out: &mut dyn Write) -> Result<(), String> {
    let io = |error: std::io::Error| format!("{}: {error}", socket.display());
    let mut stream = UnixStream::connect(socket).map_err(io)?;
    stream.set_read_timeout(Some(WAIT)).map_err(io)?;
    stream.set_write_timeout(Some(WAIT)).map_err(io)?;
    stream.write_all(b"{\"query\":\"events\"}\n").map_err(io)?;
    let mut lines = BufReader::new(stream);
    let mut line = String::new();
    lines.read_line(&mut line).map_err(io)?;
    // the reply is checked as any other; the events are Koema Comp's own lines
    let reply: Value = match line.is_empty() {
        true => return Err("Koema Comp closed the connection without a reply".into()),
        false => {
            serde_json::from_str(&line).map_err(|_| format!("Koema Comp's reply is not JSON: {line:?}"))?
        }
    };
    if reply["version"] != VERSION {
        return Err(format!(
            "Koema Comp's reply has version {}, and this koemactl reads {VERSION}",
            reply["version"]
        ));
    }
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    // an event may take any time to come
    lines.get_ref().set_read_timeout(None).map_err(io)?;
    while !line.is_empty() && out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_ok() {
        line.clear();
        if lines.read_line(&mut line).is_err() {
            break;
        }
    }
    Ok(())
}

/// Koema Comp's `ok` to `request`, or why there is none.
fn ask(socket: &Path, request: &Value) -> Result<Value, String> {
    let io = |error: std::io::Error| format!("{}: {error}", socket.display());
    let mut stream = UnixStream::connect(socket).map_err(io)?;
    stream.set_read_timeout(Some(WAIT)).map_err(io)?;
    stream.set_write_timeout(Some(WAIT)).map_err(io)?;
    stream.write_all(format!("{request}\n").as_bytes()).map_err(io)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(io)?;
    if line.is_empty() {
        return Err("Koema Comp closed the connection without a reply".into());
    }
    let mut reply: Value =
        serde_json::from_str(&line).map_err(|_| format!("Koema Comp's reply is not JSON: {line:?}"))?;
    if reply["version"] != VERSION {
        return Err(format!(
            "Koema Comp's reply has version {}, and this koemactl reads {VERSION}",
            reply["version"]
        ));
    }
    match reply.get("error").and_then(Value::as_str) {
        Some(error) => Err(error.to_owned()),
        None => Ok(reply["ok"].take()),
    }
}
