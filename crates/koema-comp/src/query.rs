//! The canal de consultas: a local socket where a program asks, one JSON line at a time, what
//! Koema Comp has in force, or tells it what to do with the windows, and gets one JSON line back. The
//! format is in `docs/canal-de-consultas.md`.
//!
//! Any program of the user that can open the socket may ask and command: it sits in the user's
//! 0700 runtime directory with mode 0600 (ADR 0001). No command starts a
//! program, reads what a window or the screen shows or changes who may bind the Protocolo Koema;
//! the one query that photographs the screen, `picture`, answers only to a Koema Comp started with
//! `--screen-pictures-for-all-apps`.

use std::{
    cell::Cell,
    io::{self, ErrorKind, Read, Write},
    os::{
        fd::{AsFd, BorrowedFd},
        unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use koema_config::{koema_comp::TilingLayout, shortcuts::Action};
use serde_json::{Value, json};
use smithay::{
    backend::input::InputTime,
    reexports::calloop::{
        Interest, LoopHandle, Mode, PostAction,
        generic::{Generic, NoIoDrop},
        timer::{TimeoutAction, Timer},
    },
    utils::IsAlive,
};

use crate::{State, shortcuts::Shortcut, workspaces::WindowMode};

/// The format's version, in every reply; raised when a reply changes in a way an old client
/// would misread.
pub const VERSION: u32 = 1;
/// The longest request: past it the client gets an error and is closed.
const MAX_REQUEST: usize = 64 * 1024;
/// Connections open at once; one more is closed at once.
const MAX_CONNECTIONS: usize = 32;
/// How long a connection may say nothing before it is closed, so that silent clients never keep
/// the others out: the Painel de Configurações asks as soon as it connects.
const IDLE: Duration = Duration::from_secs(2);
/// Subscribers of the event stream at once, besides the connections; one more gets an error.
pub const MAX_SUBSCRIBERS: usize = 8;

/// The input devices Koema Comp uses, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputDevices {
    pub keyboards: u32,
    pub mice: u32,
    pub touchpads: u32,
}

/// The command only the Painel de Configurações may give: the pace, 30 or 60 frames a second, of
/// the next screen-sharing session (the chooser of the portal is a window of the Painel).
pub const SCREEN_SHARE_RATE: &str = "screen-share-rate";

/// The reply to one request line, a line itself.
pub fn answer(state: &mut State, request: &[u8]) -> Vec<u8> {
    answer_from(state, request, false)
}

/// [`answer`] for a connection that is the Painel's, or not: the Painel's connection is the one
/// whose program is `koema-painel` beside Koema Comp (ADR 0001); to any other the command
/// [`SCREEN_SHARE_RATE`] is as unknown as any other name.
pub fn answer_from(state: &mut State, request: &[u8], painel: bool) -> Vec<u8> {
    if painel
        && !state.is_locked()
        && let Ok(request) = serde_json::from_slice::<Value>(request)
        && request.get("command").and_then(Value::as_str) == Some(SCREEN_SHARE_RATE)
    {
        let reply = match request.get("fps").and_then(Value::as_u64) {
            Some(fps @ (30 | 60)) => {
                state.set_share_rate(fps as u32);
                json!({"version": VERSION, "ok": Value::Null})
            }
            _ => json!({"version": VERSION, "error": "\"fps\" is not 30 or 60"}),
        };
        return format!("{reply}\n").into_bytes();
    }
    let reply = match serde_json::from_slice::<Value>(request) {
        Err(error) => json!({"version": VERSION, "error": format!("the request is not JSON: {error}")}),
        // locked, a script neither sees nor moves the session; the monitors may be turned off
        // and on, which the idleness program does right after locking
        Ok(request)
            if state.is_locked()
                && ![Some(POWER_OFF_MONITORS), Some(POWER_ON_MONITORS)]
                    .contains(&request.get("command").and_then(Value::as_str)) =>
        {
            json!({"version": VERSION, "error": LOCKED})
        }
        Ok(request) if request.get("command").is_some() => match request["command"].as_str() {
            _ if request.get("query").is_some() => {
                json!({"version": VERSION, "error": "the request has both \"query\" and \"command\""})
            }
            None => json!({"version": VERSION, "error": "the \"command\" is not a string"}),
            Some(name) => match state.followed_by_the_pointer(|state| command(state, name, &request)) {
                Ok(ok) => json!({"version": VERSION, "ok": ok}),
                Err(error) => json!({"version": VERSION, "error": error}),
            },
        },
        Ok(request) => match request.get("query").and_then(Value::as_str) {
            None => json!({"version": VERSION, "error": "the request has no \"query\""}),
            Some("picture") if !state.screen_pictures_for_all_apps => {
                json!({"version": VERSION, "error": PICTURE_OFF})
            }
            // the next frame drawn, of the first monitor to draw one, saved at "path" as a PPM
            Some("picture") => match request.get("path").and_then(Value::as_str) {
                Some(path) => {
                    state.picture_asked = Some(path.into());
                    state.redraw_queued = true;
                    json!({"version": VERSION, "ok": Value::Null})
                }
                None => json!({"version": VERSION, "error": "the picture query has no \"path\""}),
            },
            Some(query) => match ask(state, query) {
                Some(ok) => json!({"version": VERSION, "ok": ok}),
                None => json!({"version": VERSION, "error": format!("unknown query \"{query}\"")}),
            },
        },
    };
    let mut line = reply.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// The actions a command may run, each by its name in `[shortcuts]` with hyphens. Closed: none
/// starts a program (the terminal, the browser, the user's own shortcuts), ends the session, or
/// is the Koema Shell's or the keyboard's (the Menu Iniciar, the keyboard layout).
const COMMANDS: &[Action] = {
    use Action::*;
    &[
        ToggleTiling,
        FocusLeft,
        FocusDown,
        FocusUp,
        FocusRight,
        MoveWindowLeft,
        MoveWindowDown,
        MoveWindowUp,
        MoveWindowRight,
        GrowHorizontally,
        ShrinkHorizontally,
        GrowVertically,
        ShrinkVertically,
        NextTilingLayout,
        PreviousTilingLayout,
        ToggleFloating,
        ToggleMonocle,
        StackLeft,
        StackDown,
        StackUp,
        StackRight,
        Unstack,
        UnstackAll,
        StackAll,
        StackNext,
        StackPrevious,
        StackMoveNext,
        StackMovePrevious,
        ToggleStackNewWindows,
        CloseWindow,
        MaximizeWindow,
        RestoreWindow,
        UnminimizeWindow,
        ShowDesktop,
        WindowToLeftMonitor,
        WindowToRightMonitor,
        NewWorkspace,
        PreviousWorkspace,
        NextWorkspace,
        RemoveWorkspace,
        MoveWindowToPreviousWorkspace,
        MoveWindowToNextWorkspace,
        SendWindowToPreviousWorkspace,
        SendWindowToNextWorkspace,
    ]
};
/// The commands that take an argument, which no shortcut has.
const SET_TILING: &str = "set-tiling";
const SET_TILING_LAYOUT: &str = "set-tiling-layout";
const FOCUS_WINDOW: &str = "focus-window";
const FOCUS_WORKSPACE: &str = "focus-workspace";
const REMOVE_WORKSPACE: &str = "remove-workspace";
/// The reply to anything but the two commands of the monitors while the session is locked.
pub const LOCKED: &str = "the session is locked";
/// The reply to the `picture` query unless Koema Comp was started with the option that turns it on.
pub const PICTURE_OFF: &str =
    "the picture query is off: start Koema Comp with --screen-pictures-for-all-apps to turn it on";
const POWER_OFF_MONITORS: &str = "power-off-monitors";
const POWER_ON_MONITORS: &str = "power-on-monitors";

/// The actions that act on the window given as `window` instead of the focused one, and reply
/// with the one they acted on.
const ON_WINDOW: &[Action] = {
    use Action::*;
    &[
        CloseWindow,
        MaximizeWindow,
        RestoreWindow,
        WindowToLeftMonitor,
        WindowToRightMonitor,
        MoveWindowToPreviousWorkspace,
        MoveWindowToNextWorkspace,
        SendWindowToPreviousWorkspace,
        SendWindowToNextWorkspace,
    ]
};

/// The Tiling's actions that act on the window given as `window`, shown, hidden with its Área
/// de Trabalho or in its Pilha: nothing of them brings it to the screen or gives it the focus.
const ON_TILE: &[Action] = {
    use Action::*;
    &[
        ToggleFloating,
        MoveWindowLeft,
        MoveWindowDown,
        MoveWindowUp,
        MoveWindowRight,
        GrowHorizontally,
        ShrinkHorizontally,
        GrowVertically,
        ShrinkVertically,
        ToggleMonocle,
        StackLeft,
        StackDown,
        StackUp,
        StackRight,
        Unstack,
        StackNext,
        StackPrevious,
        StackMoveNext,
        StackMovePrevious,
    ]
};

/// The actions that act on the Área de Trabalho given as `workspace` instead of the active
/// one, shown or hidden, which stays so.
const ON_WORKSPACE: &[Action] = {
    use Action::*;
    &[
        ToggleTiling,
        NextTilingLayout,
        PreviousTilingLayout,
        UnstackAll,
        StackAll,
        ToggleStackNewWindows,
        NewWorkspace,
    ]
};

/// The name of every command, for `koemactl`'s tests to keep its list equal to this one.
pub fn commands() -> Vec<String> {
    let actions = COMMANDS.iter().map(|action| action.name().replace('_', "-"));
    let others = [
        SET_TILING,
        SET_TILING_LAYOUT,
        FOCUS_WINDOW,
        FOCUS_WORKSPACE,
        POWER_OFF_MONITORS,
        POWER_ON_MONITORS,
    ];
    actions.chain(others.map(String::from)).collect()
}

/// The names of the commands that take `window`, and of those that take `workspace`, for
/// `koemactl`'s tests.
pub fn commands_on() -> (Vec<String>, Vec<String>) {
    let names = |actions: &[&[Action]]| {
        let all = actions.iter().flat_map(|actions| actions.iter());
        all.map(|action| action.name().replace('_', "-"))
            .collect::<Vec<_>>()
    };
    let others = [REMOVE_WORKSPACE, FOCUS_WORKSPACE, SET_TILING, SET_TILING_LAYOUT];
    (
        [names(&[ON_WINDOW, ON_TILE]), vec![FOCUS_WINDOW.into()]].concat(),
        [names(&[ON_WORKSPACE]), others.map(String::from).to_vec()].concat(),
    )
}

/// The number at `key` of `request`, when it has one.
fn number(request: &Value, key: &str) -> Result<Option<u64>, String> {
    let Some(value) = request.get(key) else {
        return Ok(None);
    };
    let number = value.as_u64();
    number
        .map(Some)
        .ok_or_else(|| format!("\"{key}\" is not a number: {value}"))
}

/// Runs the command `name` of `request`, as its shortcut would, and gives its `ok`: by then the
/// windows have their new places and sizes, and the apps may not have drawn them yet. One with
/// nothing to act on is done all the same.
fn command(state: &mut State, name: &str, request: &Value) -> Result<Value, String> {
    let action = COMMANDS
        .iter()
        .find(|action| action.name().replace('_', "-") == name);
    let on_tile = action.is_some_and(|action| ON_TILE.contains(action));
    let on_window = on_tile || action.is_some_and(|action| ON_WINDOW.contains(action));
    let on_workspace = action.is_some_and(|action| ON_WORKSPACE.contains(action))
        || [REMOVE_WORKSPACE, FOCUS_WORKSPACE, SET_TILING, SET_TILING_LAYOUT].contains(&name);
    let window = match number(request, "window")? {
        Some(_) if !on_window && name != FOCUS_WINDOW => {
            return Err(format!("{name} does not take \"window\""));
        }
        Some(number) => {
            let mut windows = state.listed_windows().into_iter().map(|(window, _)| window);
            let window = windows.find(|window| window.number() == number);
            Some(window.ok_or_else(|| format!("\"window\": there is no window {number}"))?)
        }
        None => None,
    };
    let workspace = match number(request, "workspace")? {
        Some(_) if !on_workspace => {
            return Err(format!("{name} does not take \"workspace\""));
        }
        Some(number) => {
            let place = state.workspaces.iter().find_map(|(output, workspaces)| {
                let mut list = workspaces.list.iter();
                let index = list.position(|workspace| workspace.id.number() == number)?;
                Some((output.clone(), index))
            });
            Some(place.ok_or_else(|| format!("\"workspace\": there is no workspace {number}"))?)
        }
        None => None,
    };
    let time = InputTime::now();
    // the Área de Trabalho given or the one the shortcuts act on: as for them, none while a
    // window is dragged, which its grab would map again
    let dragging = state.seat.get_pointer().unwrap().is_grabbed();
    let area = workspace
        .clone()
        .filter(|_| !dragging)
        .or_else(|| state.active_area());
    match (name, action) {
        (SET_TILING, _) => {
            let on = request.get("on").and_then(Value::as_bool);
            let on = on.ok_or("set-tiling: \"on\" is missing, or is not true or false")?;
            let is = area
                .as_ref()
                .map(|(output, index)| state.workspaces[output].list[*index].mode);
            if let Some(area) = area.filter(|_| {
                is != Some(if on {
                    WindowMode::Tiling
                } else {
                    WindowMode::Floating
                })
            }) {
                state.toggle_tiling_in(&area);
            }
        }
        (SET_TILING_LAYOUT, _) => {
            let layout = request.get("layout").and_then(Value::as_str);
            let layout = layout.ok_or("set-tiling-layout: \"layout\" is missing, or is not a string")?;
            let tiling = &state.config.tiling;
            let Some(layout) = tiling.layout_named(layout) else {
                let builtin = TilingLayout::VALUES.iter().map(|(_, name)| *name);
                let names: Vec<_> = builtin
                    .chain(tiling.layouts.iter().map(|l| l.name.as_str()))
                    .collect();
                return Err(format!("unknown layout \"{layout}\": {}", names.join(", ")));
            };
            if let Some(area) = area {
                state.set_tiling_layout_in(&area, layout);
            }
        }
        (FOCUS_WINDOW, _) => {
            let window = window.ok_or("focus-window: \"window\" is missing")?;
            state.activate_window(&window);
            return Ok(json!({"window": window.number()}));
        }
        (FOCUS_WORKSPACE, _) => {
            let (output, index) = workspace.ok_or("focus-workspace: \"workspace\" is missing")?;
            state.show_workspace_at(&output, index, time);
        }
        (REMOVE_WORKSPACE, _) if workspace.is_some() => {
            let (output, index) = workspace.unwrap();
            state.remove_workspace_at(&output, index, time);
        }
        (POWER_OFF_MONITORS, _) => state.power_off_monitors()?,
        (POWER_ON_MONITORS, _) => state.power_on_monitors(),
        (_, Some(action)) if on_window => {
            // one hidden in its Pilha is shown there first, as the focus would show it
            if let Some(window) = window.as_ref().filter(|_| on_tile)
                && let Some(area) = state.area_of(window)
            {
                state.show_in_stack(&area, window);
            }
            let Some(window) = window.or_else(|| state.focused_window()) else {
                // the monóculo is turned off with no window too
                if on_tile {
                    state.run_action(*action, None, area, time);
                }
                return Ok(Value::Null);
            };
            state.run_action(*action, Some(window.clone()), area, time);
            return Ok(json!({"window": window.number()}));
        }
        (_, Some(action)) if workspace.is_some() => {
            let focused = state.focused_window();
            state.run_action(*action, focused, area, time);
        }
        (_, Some(action)) => state.run_shortcut(Shortcut::Action(*action), time),
        (_, None) => return Err(format!("unknown command \"{name}\"")),
    }
    Ok(Value::Null)
}

/// Every Área de Trabalho, those of each monitor in its order and then those kept while their
/// monitor is away.
fn workspaces(state: &State) -> Value {
    let mut outputs: Vec<_> = state.workspaces.iter().collect();
    outputs.sort_by_key(|(output, _)| output.name());
    let on_monitors = outputs.into_iter().flat_map(|(output, workspaces)| {
        let list = workspaces.list.iter().enumerate();
        list.map(move |(index, workspace)| {
            let at = (output.name(), index + 1, index == workspaces.visible);
            (workspace, Some(at))
        })
    });
    let parked = state.parked.iter().map(|(workspace, _)| (workspace, None));
    let all = on_monitors.chain(parked).map(|(workspace, at)| {
        // each place of the layout, the window shown there first
        let places = workspace.tiled.iter().map(|shown| {
            let stack = workspace.stacks.iter().find(|stack| stack.contains(shown));
            let others = stack.into_iter().flatten().filter(|w| *w != shown);
            // one closed while its Área de Trabalho is hidden lingers until it shows
            let alive = [shown].into_iter().chain(others).filter(|w| w.alive());
            alive.map(|w| w.number()).collect::<Vec<u64>>()
        });
        let places = places.filter(|place| !place.is_empty());
        json!({
            "id": workspace.id.number(),
            "output": at.as_ref().map(|(output, ..)| output),
            "index": at.as_ref().map(|(_, index, _)| index),
            "shown": at.as_ref().is_some_and(|(.., shown)| *shown),
            "mode": match workspace.mode {
                WindowMode::Floating => "floating",
                WindowMode::Tiling => "tiling",
            },
            "layout": workspace.layout.as_ref().map(|layout| layout.name()),
            "monocle": workspace.monocle.as_ref().map(|window| window.number()),
            "stack_new_windows": workspace.stack_new_windows,
            "places": places.collect::<Vec<_>>(),
        })
    });
    all.collect()
}

/// What the subscribers of the event stream know: the two queries' answers and the focus.
#[derive(Clone, PartialEq)]
struct Told {
    workspaces: Vec<Value>,
    windows: Vec<Value>,
    /// The focused window and the Área de Trabalho the shortcuts act on.
    focus: Value,
}

impl Told {
    fn now(state: &State) -> Self {
        let list = |value: Value| match value {
            Value::Array(list) => list,
            _ => Vec::new(),
        };
        let shown = state.workspace_output().and_then(|output| {
            let workspaces = state.workspaces.get(&output)?;
            Some(workspaces.list[workspaces.visible].id.number())
        });
        Self {
            workspaces: list(workspaces(state)),
            windows: list(windows(state)),
            focus: json!({
                "window": state.focused_window().map(|window| window.number()),
                "workspace": shown,
            }),
        }
    }

    /// The `ok` of the `events` query.
    fn snapshot(&self) -> Value {
        json!({"workspaces": self.workspaces, "windows": self.windows, "focus": self.focus})
    }

    /// The event lines that take a subscriber from `self` to `now`: the objects that changed,
    /// whole, then the focus, then what went away, so that no line names a thing already gone.
    fn events_to(&self, now: &Self) -> Vec<Value> {
        // the focus has its own event: its move is not a change of the two windows
        let unfocused = |window: &Value| {
            let mut window = window.clone();
            window["focused"] = Value::Null;
            window
        };
        let gone = |old: &[Value], new: &[Value]| {
            let ids = old.iter().map(|object| object["id"].clone());
            ids.filter(|id| new.iter().all(|object| object["id"] != *id))
                .collect::<Vec<_>>()
        };
        let mut events = Vec::new();
        for workspace in now.workspaces.iter().filter(|w| !self.workspaces.contains(w)) {
            events.push(json!({"event": "workspace", "workspace": workspace}));
        }
        let told: Vec<Value> = self.windows.iter().map(unfocused).collect();
        for window in now.windows.iter().filter(|w| !told.contains(&unfocused(w))) {
            events.push(json!({"event": "window", "window": window}));
        }
        if self.focus != now.focus {
            let mut focus = now.focus.clone();
            focus["event"] = "focus".into();
            events.push(focus);
        }
        for id in gone(&self.windows, &now.windows) {
            events.push(json!({"event": "window-closed", "id": id}));
        }
        for id in gone(&self.workspaces, &now.workspaces) {
            events.push(json!({"event": "workspace-removed", "id": id}));
        }
        events
    }
}

/// The event stream: the connections that asked for `events`, which are only written to, and
/// what they know.
#[derive(Default)]
pub struct Events {
    subscribers: Vec<UnixStream>,
    told: Option<Told>,
    /// `koema-comp.toml` was read again since the subscribers were last told.
    pub(crate) reloaded: bool,
}

impl Events {
    pub fn subscribers(&self) -> usize {
        self.subscribers.len()
    }
}

/// `stream`'s other end closed it whole. One that only stopped writing is still there: nothing
/// is read from a subscriber.
fn hung_up(stream: &UnixStream) -> bool {
    let mut fd = libc::pollfd {
        fd: std::os::fd::AsRawFd::as_raw_fd(stream),
        events: 0,
        revents: 0,
    };
    // SAFETY: one valid pollfd, and no wait
    let ready = unsafe { libc::poll(&mut fd, 1, 0) };
    ready > 0 && fd.revents & (libc::POLLHUP | libc::POLLERR) != 0
}

impl State {
    /// Tells the subscribers of the event stream what changed since they were last told, a line
    /// for each object that changed, with its state now: two changes to one object between two
    /// tellings are one line. Run after each event-loop dispatch.
    // shortcut: with a subscriber, the whole state is built and compared at every dispatch;
    // mark what changed where it changes if that ever shows in a profile
    pub(crate) fn tell_events(&mut self) {
        if self.events.subscribers.is_empty() {
            self.events.told = None;
            self.events.reloaded = false;
            return;
        }
        let mut now = Told::now(self);
        // a held button or a drag hides the Área the shortcuts act on: it is still the one told
        if let Some(told) = &self.events.told
            && self.seat.get_pointer().unwrap().is_grabbed()
        {
            now.focus["workspace"] = told.focus["workspace"].clone();
        }
        let mut events = Vec::new();
        if std::mem::take(&mut self.events.reloaded) {
            events.push(json!({"event": "config-reloaded"}));
        }
        if let Some(told) = &self.events.told {
            events.extend(told.events_to(&now));
        }
        self.events.told = Some(now);
        for mut event in events {
            event["version"] = VERSION.into();
            let line = format!("{event}\n");
            // one whose socket is full, or that went away, is closed: it subscribes again and
            // gets the whole state
            let sent =
                |mut stream: &UnixStream| matches!(stream.write(line.as_bytes()), Ok(n) if n == line.len());
            self.events.subscribers.retain(sent);
        }
    }
}

/// Every window the user has, by its number.
fn windows(state: &State) -> Value {
    let focused = state.focused_window();
    let mut windows = state.listed_windows();
    windows.sort_by_key(|(window, _)| window.number());
    let windows = windows.into_iter().map(|(window, _)| {
        json!({
            "id": window.number(),
            "app_id": window.class(),
            "title": window.title(),
            "workspace": state.workspace_of(&window).map(|id| id.number()),
            "floating": !window.is_tiled(),
            "minimized": state.is_minimized(&window),
            "maximized": window.is_maximized(),
            "fullscreen": window.is_fullscreen(),
            "ignored": window.ignored(),
            "focused": focused.as_ref() == Some(&window),
        })
    });
    windows.collect()
}

fn ask(state: &mut State, query: &str) -> Option<Value> {
    Some(match query {
        "session" => json!({
            "mode": if state.window_mode { "window" } else { "real-session" },
            "modifier": state.modifier().name(),
        }),
        "outputs" => outputs(state),
        "workspaces" => workspaces(state),
        "windows" => windows(state),
        // on a connection of the socket this subscribes too (see `Connection::subscribe`)
        "events" => Told::now(state).snapshot(),
        "input-devices" => match state.input_devices {
            Some(InputDevices {
                keyboards,
                mice,
                touchpads,
            }) => json!({"keyboards": keyboards, "mice": mice, "touchpads": touchpads}),
            None => Value::Null,
        },
        "keyboard" => keyboard(state),
        "effects" => json!({
            "quality": state.config.effects.quality.name(),
            "in_force": state.quality.name(),
            "renderer": state.renderer,
        }),
        _ => return None,
    })
}

/// Every monitor plugged in, on or off, with the modes it offers and where it is.
fn outputs(state: &State) -> Value {
    let outputs = state.present().into_iter().map(|monitor| {
        let output = state.space.outputs().chain(&state.mirrors).find(|o| o.name() == monitor.name);
        let current = output.and_then(|o| o.current_mode());
        let logical = output.and_then(|o| state.space.output_geometry(o));
        let id = match &monitor.id {
            koema_config::koema_comp::MonitorId::Edid { make, model, serial } => {
                json!({"make": make, "model": model, "serial": serial})
            }
            koema_config::koema_comp::MonitorId::Connector(connector) => json!({"connector": connector}),
        };
        let modes: Vec<Value> = monitor
            .modes
            .iter()
            .enumerate()
            .map(|(index, mode)| {
                json!({
                    "width": mode.size.w,
                    "height": mode.size.h,
                    "refresh_mhz": mode.refresh,
                    "preferred": index == monitor.preferred,
                })
            })
            .collect();
        json!({
            "connector": monitor.name,
            "make": monitor.properties.make,
            "model": monitor.properties.model,
            "serial": monitor.properties.serial_number,
            "id": id,
            "enabled": output.is_some(),
            "modes": modes,
            "current_mode": current.and_then(|mode| monitor.modes.iter().position(|m| *m == mode)),
            "logical": logical.map(|r| json!({"x": r.loc.x, "y": r.loc.y, "width": r.size.w, "height": r.size.h})),
            "scale": output.map(|o| o.current_scale().fractional_scale()),
        })
    });
    Value::Array(outputs.collect())
}

/// The keymap's layouts with their codes and names, and the one in force.
fn keyboard(state: &mut State) -> Value {
    let (layouts, active) = state.layouts_in_force();
    let layouts: Vec<Value> = layouts
        .into_iter()
        .map(|(codes, name)| {
            let (code, variant) = codes.unzip();
            json!({"layout": code, "variant": variant, "name": name})
        })
        .collect();
    json!({"layouts": layouts, "active": active})
}

/// `line` is the request that subscribes to the events.
fn asks_for_events(line: &[u8]) -> bool {
    let asked = serde_json::from_slice::<Value>(line);
    asked.is_ok_and(|asked| asked["query"] == "events" && asked.get("command").is_none())
}

/// A client of the socket: what it sent that is not a whole line yet.
pub struct Connection {
    stream: UnixStream,
    received: Vec<u8>,
    /// Whether the program on the other end is the Painel, known at the connection.
    painel: bool,
}

impl Connection {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        let koema_comp = std::env::current_exe().unwrap_or_default();
        let painel = rustix::net::sockopt::socket_peercred(&stream)
            .is_ok_and(|peer| crate::shell::runs_painel(peer.pid.as_raw_nonzero().get(), &koema_comp));
        Ok(Self {
            stream,
            received: Vec::new(),
            painel,
        })
    }

    /// Reads what the client sent and answers each whole line. `false`: the connection is to be
    /// closed, because the client went away, sent too much or does not read its replies.
    pub fn readable(&mut self, state: &mut State) -> bool {
        let mut chunk = [0; 4096];
        // a client that keeps writing is read again at the next wakeup, after the others
        for _ in 0..16 {
            match (&self.stream).read(&mut chunk) {
                // the end: a last request without its newline is answered too
                Ok(0) => {
                    let rest = std::mem::take(&mut self.received);
                    if asks_for_events(&rest) {
                        // it will write no more, and may go on reading
                        self.subscribe(state);
                    } else if !rest.is_empty() {
                        self.reply(&answer_from(state, &rest, self.painel));
                    }
                    return false;
                }
                Ok(n) => self.received.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
            while let Some(end) = self.received.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.received.drain(..=end).collect();
                // locked, `answer` refuses it as it does the rest
                if asks_for_events(&line[..end]) && !state.is_locked() {
                    self.subscribe(state);
                    return false;
                }
                if !self.reply(&answer_from(state, &line[..end], self.painel)) {
                    return false;
                }
            }
            if self.received.len() > MAX_REQUEST {
                let error = json!({
                    "version": VERSION,
                    "error": format!("the request is longer than {MAX_REQUEST} bytes"),
                });
                self.reply(format!("{error}\n").as_bytes());
                return false;
            }
        }
        true
    }

    /// Answers `events` with the whole state and makes this connection a subscriber: from here
    /// on it is only written to, in [`State::tell_events`], and the caller stops reading it.
    fn subscribe(&mut self, state: &mut State) {
        // the others hear first of what was done since the last dispatch, and the state the
        // newcomer starts from is the one they all have
        state.tell_events();
        state.events.subscribers.retain(|stream| !hung_up(stream));
        if state.events.subscribers.len() >= MAX_SUBSCRIBERS {
            let error = format!("there are already {MAX_SUBSCRIBERS} subscribers of the events");
            self.reply(format!("{}\n", json!({"version": VERSION, "error": error})).as_bytes());
            return;
        }
        let told = state.events.told.take().unwrap_or_else(|| Told::now(state));
        let reply = json!({"version": VERSION, "ok": told.snapshot()});
        let sent = self.reply(format!("{reply}\n").as_bytes());
        if let Some(stream) = self.stream.try_clone().ok().filter(|_| sent) {
            state.events.subscribers.push(stream);
        }
        // with no subscriber left, the next one starts from the state then
        state.events.told = (!state.events.subscribers.is_empty()).then_some(told);
    }

    /// Writes `line` whole without waiting, or says it could not: a client whose socket is
    /// full is not read from again.
    fn reply(&self, line: &[u8]) -> bool {
        matches!((&self.stream).write(line), Ok(n) if n == line.len())
    }
}

impl AsFd for Connection {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

/// The socket file, removed when this is dropped.
pub struct Socket(PathBuf);

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Opens the socket in `$XDG_RUNTIME_DIR` as `koema-comp.<WAYLAND_DISPLAY>.<pid>.sock` and puts
/// its path in `KOEMA_COMP_SOCKET` for the programs Koema Comp starts. Without it, the variable is
/// removed, so they never ask another Koema Comp.
pub fn start<'l>(handle: &LoopHandle<'l, State>) -> Option<Socket> {
    let socket = listen(handle);
    // SAFETY: on the main thread at the start, as `WAYLAND_DISPLAY` is set. The name of before, of a
    // session this one may run in: what Koema Comp starts never asks another
    unsafe { std::env::remove_var("KOEMAWM_SOCKET") };
    match &socket {
        // SAFETY: on the main thread at the start, as `WAYLAND_DISPLAY` is set
        Ok(socket) => unsafe { std::env::set_var("KOEMA_COMP_SOCKET", &socket.0) },
        Err(error) => {
            unsafe { std::env::remove_var("KOEMA_COMP_SOCKET") };
            eprintln!(
                "{}",
                gettext("Koema Comp: sem canal de consultas, o Painel de Configurações não saberá dos monitores e dispositivos: {error}")
                    .replace("{error}", error)
            );
        }
    }
    socket.ok()
}

fn listen<'l>(handle: &LoopHandle<'l, State>) -> Result<Socket, String> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| gettext("a variável XDG_RUNTIME_DIR não existe"))?;
    let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_default();
    // WAYLAND_DISPLAY may be a path
    let display = std::path::Path::new(&display).file_name().unwrap_or_default();
    let mut name = std::ffi::OsString::from("koema-comp.");
    name.push(display);
    name.push(format!(".{}.sock", std::process::id()));
    let path = PathBuf::from(runtime_dir).join(name);

    let error = |e: io::Error| e.to_string();
    // a file left by a Koema Comp that had this pid
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(error)?;
    let socket = Socket(path);
    std::fs::set_permissions(&socket.0, std::fs::Permissions::from_mode(0o600)).map_err(error)?;
    listener.set_nonblocking(true).map_err(error)?;

    // each connection holds a clone: the count of those alive
    let open = Rc::new(());
    let clients = handle.clone();
    handle
        .insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            move |_, listener, _| {
                loop {
                    let stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(PostAction::Continue),
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        // out of file descriptors, say: the waiting client stays queued
                        // shortcut: the level-triggered listener then wakes the loop until a
                        // descriptor is free; drop the queued client if that is ever seen
                        Err(_) => return Ok(PostAction::Continue),
                    };
                    if Rc::strong_count(&open) > MAX_CONNECTIONS {
                        continue;
                    }
                    let Ok(connection) = Connection::new(stream) else {
                        continue;
                    };
                    let alive = open.clone();
                    let heard = Rc::new(Cell::new(Instant::now()));
                    let heard_now = heard.clone();
                    let Ok(token) = clients.insert_source(
                        Generic::new(connection, Interest::READ, Mode::Level),
                        move |_, connection: &mut NoIoDrop<Connection>, state| {
                            let _alive = &alive;
                            heard_now.set(Instant::now());
                            // SAFETY: the connection is not dropped here, only read and written
                            let open = unsafe { connection.get_mut() }.readable(state);
                            Ok(if open {
                                PostAction::Continue
                            } else {
                                PostAction::Remove
                            })
                        },
                    ) else {
                        continue;
                    };
                    let connections = clients.clone();
                    let _ = clients.insert_source(Timer::from_duration(IDLE), move |now, _, _| {
                        let silent = now.saturating_duration_since(heard.get());
                        if silent < IDLE {
                            return TimeoutAction::ToDuration(IDLE - silent);
                        }
                        // nothing when the client already went away
                        connections.remove(token);
                        TimeoutAction::Drop
                    });
                }
            },
        )
        .map_err(|e| e.error.to_string())?;
    Ok(socket)
}
