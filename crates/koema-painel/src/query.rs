//! Koema Comp's query channel (`docs/canal-de-consultas.md`): a question, its answer; and what the
//! pages of options learn of the Koema Comp running, asked again at every reading of the files.

use std::{
    cell::Cell,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

use koema_config::{
    koema_comp::{Level, Quality},
    shortcuts::Modifier,
};
use serde_json::Value;

/// How long Koema Comp has to answer.
// shortcut: the window waits for the answer, up to this long; ask from another thread if
// Koema Comp is ever slow to answer
const WAIT: Duration = Duration::from_millis(500);

/// Koema Comp's answer to `query`, or `None` outside Koema Comp (no `KOEMA_COMP_SOCKET`) or with no
/// answer.
pub fn ask(query: &str) -> Option<Value> {
    ask_at(Path::new(&koema_config::compositor_socket()?), query)
}

/// The answer to `query` of the channel at `socket`.
pub fn ask_at(socket: &Path, query: &str) -> Option<Value> {
    ask_all(socket, &[query])?.pop()?
}

/// The answers to `queries`, in order, asked on one connection: `None` when the channel is not
/// there, and `None` for each query with no answer of version 1.
fn ask_all(socket: &Path, queries: &[&str]) -> Option<Vec<Option<Value>>> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(WAIT)).ok()?;
    stream.set_write_timeout(Some(WAIT)).ok()?;
    let requests: String = (queries.iter())
        .map(|query| format!("{}\n", serde_json::json!({ "query": query })))
        .collect();
    stream.write_all(requests.as_bytes()).ok()?;
    // a Koema Comp that let one wait past `WAIT` is not waited for again for each of the rest
    let mut lines = BufReader::new(stream).lines().map_while(Result::ok).fuse();
    Some(
        queries
            .iter()
            .map(|_| lines.next().as_deref().and_then(parse))
            .collect(),
    )
}

/// Tells Koema Comp the pace the user chose for the screen sharing the portal is about to start,
/// 30 or 60 frames a second: whether it took it. Only the Painel's own connection is heard.
pub fn tell_share_rate(fps: u32) -> bool {
    koema_config::compositor_socket().is_some_and(|socket| tell_share_rate_at(Path::new(&socket), fps))
}

/// [`tell_share_rate`] to the channel at `socket`.
pub fn tell_share_rate_at(socket: &Path, fps: u32) -> bool {
    let Ok(mut stream) = UnixStream::connect(socket) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(WAIT));
    let _ = stream.set_write_timeout(Some(WAIT));
    let request = serde_json::json!({ "command": "screen-share-rate", "fps": fps });
    if writeln!(stream, "{request}").is_err() {
        return false;
    }
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).is_ok() && parse(&line).is_some()
}

/// The result in an answer line of version 1; `None` for an error or another version.
pub fn parse(line: &str) -> Option<Value> {
    let mut answer: Value = serde_json::from_str(line).ok()?;
    if answer["version"] != 1 {
        return None;
    }
    answer.get_mut("ok").map(Value::take)
}

/// How many times a Koema Comp that gave no answer is asked again, a second apart.
const ASK_AGAIN: u8 = 3;

/// How many times in a row Koema Comp, there to be asked, gave no answer: a Koema Comp too busy to
/// answer in time is asked again, a few times, rather than a page being left saying it is
/// outside Koema Comp until it asks again for another reason.
#[derive(Default)]
pub struct Unanswered(Cell<u8>);

impl Unanswered {
    /// After asking: runs `ask` in a second when Koema Comp is there to be asked and the question
    /// was not `answered`, up to [`ASK_AGAIN`] times in a row; whether it will.
    pub fn ask_again(&self, answered: bool, ask: impl FnOnce() + 'static) -> bool {
        if answered || koema_config::compositor_socket().is_none() {
            self.0.set(0);
        } else if self.0.get() < ASK_AGAIN {
            self.0.set(self.0.get() + 1);
            gtk4::glib::timeout_add_local_once(Duration::from_secs(1), ask);
            return true;
        }
        false
    }

    /// The next question with no answer is asked again [`ASK_AGAIN`] times, as the first was.
    pub fn reset(&self) {
        self.0.set(0);
    }
}

/// What Koema Comp answers that the pages of options use; a field per query.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Running {
    /// `session`: Koema Comp is a window inside another session.
    pub window_mode: bool,
    /// `session`: the run mode's modifier, the key `Mod` is.
    pub modifier: Option<Modifier>,
    /// `input-devices`: how many touchpads there are; `None`, not known (window mode).
    pub touchpads: Option<u64>,
    /// `keyboard`: the layouts in force, by their readable names.
    pub layouts: Vec<String>,
    /// `effects`: `[effects] quality` as Koema Comp last read it; `None`, not known (a Koema Comp
    /// without the query).
    pub quality: Option<Quality>,
    /// `effects`: the level Koema Comp draws at.
    pub in_force: Option<Level>,
    /// `effects`: the renderer's name, which `auto` picks the level by.
    pub renderer: Option<String>,
}

/// Koema Comp's answers on the socket of `KOEMA_COMP_SOCKET`; `None` outside Koema Comp.
pub fn running() -> Option<Running> {
    running_at(Path::new(&koema_config::compositor_socket()?))
}

/// The answers on `socket`; `None` when nothing there answers as Koema Comp does.
pub fn running_at(socket: &Path) -> Option<Running> {
    let queries = ["session", "input-devices", "keyboard", "effects"];
    let mut answers = ask_all(socket, &queries)?.into_iter();
    let (session, devices, keyboard) = (answers.next()??, answers.next()??, answers.next()??);
    // a Koema Comp older than the query still answers the rest
    let effects = answers.next().flatten().unwrap_or_default();
    let quality = |field: &str| {
        let name = effects.get(field).and_then(Value::as_str)?;
        Some(Quality::VALUES.iter().find(|(_, n)| *n == name)?.0)
    };
    Some(Running {
        window_mode: match session.get("mode")?.as_str()? {
            "window" => true,
            "real-session" => false,
            _ => return None,
        },
        modifier: session
            .get("modifier")
            .and_then(Value::as_str)
            .and_then(Modifier::named),
        touchpads: devices.get("touchpads").and_then(Value::as_u64),
        layouts: keyboard
            .get("layouts")?
            .as_array()?
            .iter()
            .filter_map(|layout| Some(layout.get("name")?.as_str()?.to_owned()))
            .collect(),
        quality: quality("quality"),
        in_force: match quality("in_force") {
            Some(Quality::Fixed(level)) => Some(level),
            _ => None,
        },
        renderer: effects.get("renderer").and_then(Value::as_str).map(str::to_owned),
    })
}
