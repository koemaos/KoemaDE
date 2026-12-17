//! The Tiling of the Área de Trabalho the user is on, as the Tiling page shows it live: read from
//! Koema Comp's canal de consultas (`docs/canal-de-consultas.md`), whose events say when it changes by
//! another way (a shortcut, the Ilha's Widget, going to another Área), and changed with its
//! commands `set-tiling` and `set-tiling-layout`. The model here follows the lines of the
//! channel; the window that reads the socket is in `tiling_state_view.rs`.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};
/// How long Koema Comp has to answer.
const WAIT: Duration = Duration::from_millis(500);
/// The Tiling of one Área de Trabalho.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// Its number on the channel, what a command's `workspace` takes.
    pub area: u64,
    pub tiling: bool,
    /// Its layout, kept while it floats; none where Tiling was never turned on.
    pub layout: Option<String>,
}
/// The Áreas de Trabalho as the channel last said them, and the one the shortcuts act on.
#[derive(Debug, Default, Clone)]
pub struct Follow {
    workspaces: Vec<Value>,
    focus: Option<u64>,
}
impl Follow {
    /// From the `ok` of the reply to `{"query":"events"}`: every Área and the focus.
    pub fn from_state(state: &Value) -> Self {
        Self {
            workspaces: state["workspaces"].as_array().cloned().unwrap_or_default(),
            focus: state["focus"]["workspace"].as_u64(),
        }
    }
    /// Takes in one event line of the channel; whether it changed what [`Follow::live`] says.
    pub fn event(&mut self, line: &Value) -> bool {
        let before = self.live();
        match line["event"].as_str() {
            Some("workspace") => {
                let area = line["workspace"].clone();
                match self.workspaces.iter_mut().find(|known| known["id"] == area["id"]) {
                    Some(known) => *known = area,
                    None => self.workspaces.push(area),
                }
            }
            Some("workspace-removed") => self.workspaces.retain(|known| known["id"] != line["id"]),
            Some("focus") => self.focus = line["workspace"].as_u64(),
            _ => {}
        }
        self.live() != before
    }
    /// The Tiling of the Área the shortcuts act on; of the first one shown when the channel names
    /// none; none with no Área.
    pub fn live(&self) -> Option<Live> {
        let focused = self.focus.and_then(|id| {
            self.workspaces
                .iter()
                .find(|area| area["id"].as_u64() == Some(id))
        });
        let area = focused.or_else(|| self.workspaces.iter().find(|area| area["shown"] == true))?;
        Some(Live {
            area: area["id"].as_u64()?,
            tiling: area["mode"] == "tiling",
            layout: area["layout"].as_str().map(str::to_owned),
        })
    }
}
/// What Koema Comp answers `request` with on the channel at `socket`, `Ok` or the error it gives.
fn ask(socket: &Path, request: &Value) -> Result<Value, String> {
    let io = |error: std::io::Error| error.to_string();
    let mut stream = UnixStream::connect(socket).map_err(io)?;
    stream.set_read_timeout(Some(WAIT)).map_err(io)?;
    stream.set_write_timeout(Some(WAIT)).map_err(io)?;
    stream.write_all(format!("{request}\n").as_bytes()).map_err(io)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(io)?;
    let mut answer: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
    match answer.get("error").and_then(Value::as_str) {
        Some(error) => Err(error.to_owned()),
        None => Ok(answer["ok"].take()),
    }
}
/// Puts the Área `area` in Tiling or back to Flutuante.
pub fn set_tiling(socket: &Path, area: u64, on: bool) -> Result<(), String> {
    ask(
        socket,
        &json!({"command": "set-tiling", "on": on, "workspace": area}),
    )
    .map(drop)
}
/// Gives the Área `area` the layout named `layout`; in force at once in Tiling, and for when the
/// Tiling is turned on in an Área that floats.
pub fn set_layout(socket: &Path, area: u64, layout: &str) -> Result<(), String> {
    ask(
        socket,
        &json!({"command": "set-tiling-layout", "layout": layout, "workspace": area}),
    )
    .map(drop)
}
/// Subscribes to the events of the channel at `socket`: the connection, to read the lines that
/// come after, and the state the first reply gives. `Err` when Koema Comp is not there, does not
/// answer or has no room for one more subscriber.
pub fn subscribe(socket: &Path) -> Result<(UnixStream, Follow), String> {
    let io = |error: std::io::Error| error.to_string();
    let mut stream = UnixStream::connect(socket).map_err(io)?;
    stream.set_read_timeout(Some(WAIT)).map_err(io)?;
    stream.set_write_timeout(Some(WAIT)).map_err(io)?;
    stream.write_all(b"{\"query\":\"events\"}\n").map_err(io)?;
    // one byte at a time up to the end of the line: what comes after is read where it is waited for
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        use std::io::Read;
        match stream.read(&mut byte).map_err(io)? {
            0 => return Err("Koema Comp closed the connection".into()),
            _ if byte[0] == b'\n' => break,
            _ => line.push(byte[0]),
        }
    }
    let reply: Value = serde_json::from_slice(&line).map_err(|error| error.to_string())?;
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    stream.set_read_timeout(None).map_err(io)?;
    Ok((stream, Follow::from_state(&reply["ok"])))
}
