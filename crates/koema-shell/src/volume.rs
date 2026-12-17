//! The Ilha's volume Widget: what it shows of the default output's volume and mute, as the
//! sound server reports them ([`pulse`]), and what the wheel and a click ask it for. Its view is
//! [`crate::zones::island_volume`].

use gettextrs::gettext;

use crate::notifications::cut;

pub mod pulse;

/// The Painel de Configurações' page of the sound, which the Painel do volume leads to.
pub const PAGE: &str = "som";

/// libpulse's 100%, the unit of the volumes [`output`] is given.
pub const NORMAL: u32 = 0x10000;
/// How far one step of the wheel moves the volume, in percent.
const STEP: i64 = 5;

/// The default output, as the Widget knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Output {
    /// Its loudest channel's volume, in percent; above 100 when another program set it so.
    pub percent: u32,
    pub muted: bool,
}

/// The default output the server names, with the volume of each of its channels (in units of
/// [`NORMAL`]) and its mute; `None` for no real output: the server's dummy, or none found.
pub fn output(name: &str, channels: &[u32], muted: bool) -> Option<Output> {
    let loudest = channels.iter().max().filter(|_| name != "auto_null")?;
    Some(Output {
        percent: percent(*loudest),
        muted,
    })
}

/// A volume in units of [`NORMAL`], in percent.
fn percent(volume: u32) -> u32 {
    ((u64::from(volume) * 100 + u64::from(NORMAL) / 2) / u64::from(NORMAL)) as u32
}

/// The most letters of a device's description or an app's name that the page shows.
pub const MAX_NAME: usize = 60;
/// The icon of an app that names none, or none the model trusts.
pub const FALLBACK_ICON: &str = "audio-x-generic-symbolic";

/// An output or an input, as the Painel's Som page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// The server's name for it: what the setters take. Data, never cut; shown, cut, only to tell
    /// two devices of one description apart ([`told_apart`]).
    pub name: String,
    /// What the page shows: the server's description, cut, as plain text; the name when the
    /// server gives none.
    pub description: String,
    /// Its loudest channel's volume, in percent; above 100 when another program set it so.
    pub percent: u32,
    pub muted: bool,
    /// Whether it is the one the server uses by default.
    pub default: bool,
    /// The description of the port in use ("Headphones", "HDMI / DisplayPort 1"), as plain text.
    pub port: Option<String>,
    /// The name of the sound card it belongs to, as plain text.
    pub card: Option<String>,
}

impl Device {
    /// This device with the `port` in use and the `card` the server says it has, as plain text.
    pub fn found_at(self, port: Option<&str>, card: Option<&str>) -> Self {
        let plain = |said: Option<&str>| said.map(text).filter(|said| !said.is_empty());
        Self {
            port: plain(port),
            card: plain(card),
            ..self
        }
    }
}

/// What tells each of `devices` from the others, to show under its description: for the devices
/// that share a description, the first of the port in use, the card and the server's name that is
/// there in all of them and differs in every one; `None` for a device whose description is its
/// own. Two rows that read the same would be two rows to guess between.
pub fn told_apart(devices: &[Device]) -> Vec<Option<String>> {
    let ways: [fn(&Device) -> Option<String>; 3] = [
        |device| device.port.clone(),
        |device| device.card.clone(),
        // the server's names never repeat: this one always tells, and is not cut, for two that
        // differ only at the end to still differ (the row cuts what it shows in the middle)
        |device| Some(plain(&device.name)),
    ];
    devices
        .iter()
        .map(|device| {
            let twins: Vec<&Device> = (devices.iter())
                .filter(|other| other.description == device.description)
                .collect();
            if twins.len() < 2 {
                return None;
            }
            ways.iter().find_map(|way| {
                let said: Vec<Option<String>> = twins.iter().map(|twin| way(twin)).collect();
                let tells = said.iter().all(Option::is_some)
                    && said.iter().enumerate().all(|(n, one)| !said[..n].contains(one));
                tells.then(|| way(device)).flatten()
            })
        })
        .collect()
}

/// What the page lists as an output or an input: `None` for the server's dummy output
/// (`auto_null`, as [`output`]) and for a monitor (`monitor` set: the source that listens to an
/// output, not a microphone). `default` is false: the source marks the server's choice.
pub fn device(
    name: &str,
    description: Option<&str>,
    channels: &[u32],
    muted: bool,
    monitor: bool,
) -> Option<Device> {
    if name == "auto_null" || monitor {
        return None;
    }
    let shown = description.map(text).filter(|text| !text.is_empty());
    Some(Device {
        name: name.to_owned(),
        description: shown.unwrap_or_else(|| text(name)),
        percent: percent(channels.iter().copied().max().unwrap_or(0)),
        muted,
        default: false,
        port: None,
        card: None,
    })
}

/// One stream of sound that a program plays: one row of the page. Two streams of one program
/// are two rows, in the server's order, each with its own volume: the page does not guess which
/// of a program's streams are one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The server's number for the stream: what the setters take. It lasts as long as the stream.
    pub index: u32,
    /// The program's name, cut, as plain text.
    pub name: String,
    /// An icon name that is safe to look up in the icon theme: the program's own, or
    /// [`FALLBACK_ICON`].
    pub icon: String,
    pub percent: u32,
    pub muted: bool,
    /// Whether the volume can be changed: false when the stream has none or the server says it
    /// is not writable (the page shows such a row without a slider, with the mute button).
    pub adjustable: bool,
}

/// What a stream's properties say about it, all of it data from the program that plays.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stream<'a> {
    /// `application.name`.
    pub name: Option<&'a str>,
    /// `media.name`: the stream's own title, which names it when the program does not.
    pub media_name: Option<&'a str>,
    /// `application.icon_name`.
    pub icon_name: Option<&'a str>,
    pub has_volume: bool,
    pub volume_writable: bool,
}

/// The name and the icon the Painéis show for the program behind `stream`, whether it plays or
/// records: the one rule. A stream without `application.name` is named by its `media.name`, and
/// with neither by "Aplicativo", since it does make sound. The icon is the stream's own when it is
/// a name the theme may be asked for, else [`FALLBACK_ICON`]: never another program's.
pub fn who(stream: Stream) -> (String, String) {
    let named = |name: Option<&str>| name.map(text).filter(|name| !name.is_empty());
    let name = named(stream.name).or_else(|| named(stream.media_name));
    (
        // TRANSLATORS: the name of a program that makes sound and gives none
        name.unwrap_or_else(|| gettext("Aplicativo")),
        (stream.icon_name.filter(|icon| safe_icon(icon)))
            .map_or_else(|| FALLBACK_ICON.to_owned(), str::to_owned),
    )
}

/// The row of the stream `index`. Never `None`, as [`who`]. A stream whose volume cannot be
/// written stays, not adjustable. A paused stream stays too: the row goes when the stream ends,
/// as the server tells.
pub fn app(index: u32, stream: Stream, channels: &[u32], muted: bool) -> App {
    let (name, icon) = who(stream);
    App {
        index,
        name,
        icon,
        percent: percent(channels.iter().copied().max().unwrap_or(0)),
        muted,
        adjustable: stream.has_volume && stream.volume_writable,
    }
}

/// One stream of sound that a program records, as the privacy Widget has it. Which of them are
/// a program using a microphone is [`crate::privacy::microphone`]'s to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorder {
    /// The server's number for the stream. It lasts as long as the stream.
    pub index: u32,
    /// The program's name, as [`who`].
    pub name: String,
    /// The program's icon, as [`who`].
    pub icon: String,
    /// Whether the stream is paused: it records nothing while it is.
    pub corked: bool,
    /// Whether it listens to something that is not a microphone: what an output plays (the
    /// monitor of the output), or the level of a source, as a meter does.
    pub monitor: bool,
}

/// The recording stream `index`.
pub fn recorder(index: u32, stream: Stream, corked: bool, monitor: bool) -> Recorder {
    let (name, icon) = who(stream);
    Recorder {
        index,
        name,
        icon,
        corked,
        monitor,
    }
}

/// Whether a recording stream's own properties say that it is not a program using a microphone:
/// `stream.capture.sink` ("true" when it records what an output plays, which PipeWire sets itself
/// for a program that asks for a monitor) or `stream.monitor` ("true" for a meter of levels or a
/// visualizer).
pub fn listens_to_a_monitor(capture_sink: Option<&str>, meter: Option<&str>) -> bool {
    [capture_sink, meter].contains(&Some("true"))
}

/// `text` from the server as one line of plain text: control characters become spaces and the
/// ends are trimmed.
fn plain(text: &str) -> String {
    let line: String = (text.chars())
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect();
    line.trim().to_owned()
}

/// [`plain`], cut to [`MAX_NAME`].
fn text(text: &str) -> String {
    cut(&plain(text), MAX_NAME)
}

/// Whether `icon` is a name the icon theme can be asked for: letters, digits and `-_.+` only,
/// so a program cannot make the page look up a path.
fn safe_icon(icon: &str) -> bool {
    (1..=100).contains(&icon.len())
        && icon
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "-_.+".contains(letter))
        && !icon.starts_with('.')
}

/// What the Som page lists: outputs, inputs and the streams of sound, as the server last told,
/// and the streams that record, which the privacy Widget reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mixer {
    /// Whether the server answers: `None` until the first connection is made or fails, so the
    /// page tells a server with nothing listed from no server, and says neither too soon.
    pub server: Option<bool>,
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub apps: Vec<App>,
    /// The streams that programs record, in the server's order.
    pub recorders: Vec<Recorder>,
}

impl Mixer {
    /// The output in use: the one the server marks as its default. `None` when it marks none
    /// of those listed (the server's dummy, or no server).
    pub fn output(&self) -> Option<&Device> {
        self.outputs.iter().find(|device| device.default)
    }

    /// The input in use, as [`Mixer::output`].
    pub fn input(&self) -> Option<&Device> {
        self.inputs.iter().find(|device| device.default)
    }
}

/// The volume as the Painel's number says it: as it is, also above 100%.
pub fn percent_text(percent: u32) -> String {
    format!("{percent}%")
}

/// The icon of the button that mutes, by what is heard: muted and silent alike show the muted
/// one. `input` for a microphone's.
pub fn level_icon(percent: u32, muted: bool, input: bool) -> &'static str {
    match (input, muted || percent == 0, percent) {
        (false, true, _) => "audio-volume-muted-symbolic",
        (false, _, 1..34) => "audio-volume-low-symbolic",
        (false, _, 34..67) => "audio-volume-medium-symbolic",
        (false, ..) => "audio-volume-high-symbolic",
        (true, true, _) => "microphone-sensitivity-muted-symbolic",
        (true, _, 1..34) => "microphone-sensitivity-low-symbolic",
        (true, _, 34..67) => "microphone-sensitivity-medium-symbolic",
        (true, ..) => "microphone-sensitivity-high-symbolic",
    }
}

/// The icon of an output or an input in the Painel's list, by what its name and its description
/// say it is: a screen, headphones, a headset, a camera; else a speaker or a microphone.
pub fn device_icon(device: &Device, input: bool) -> &'static str {
    let said = format!("{} {}", device.name, device.description).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    match (input, has(&["headset"]), has(&["webcam", "camera", "câmera"])) {
        (true, _, true) => "camera-web-symbolic",
        (true, true, _) => "audio-headset-symbolic",
        (true, ..) if said.starts_with("bluez") => "audio-headset-symbolic",
        (true, ..) => "audio-input-microphone-symbolic",
        _ if has(&["hdmi", "displayport", "display port"]) => "video-display-symbolic",
        (_, true, _) => "audio-headset-symbolic",
        _ if has(&["headphone", "fone", "earphone", "earbud", "airpods", "bluez"]) => {
            "audio-headphones-symbolic"
        }
        _ => "audio-speakers-symbolic",
    }
}

/// The volume in `percent`, in units of [`NORMAL`].
pub fn volume(percent: u32) -> u32 {
    ((u64::from(percent) * u64::from(NORMAL) + 50) / 100) as u32
}

/// What the Widget shows.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    /// The volume, "40%"; empty without an output.
    pub text: String,
    /// The icon's name in the icon theme.
    pub icon: &'static str,
    pub tooltip: String,
    pub muted: bool,
    /// Whether there is an output: without one the Widget is dimmed, and the wheel and the
    /// middle click do nothing (a click still opens the Painel, which says so).
    pub output: bool,
}

/// What the Widget shows of `output`.
pub fn shown(output: Option<&Output>) -> Shown {
    let Some(&Output { percent, muted }) = output else {
        return Shown {
            text: String::new(),
            // not the muted icon: no output is not a muted one
            icon: "action-unavailable-symbolic",
            tooltip: gettext("Nenhuma saída de som"),
            muted: false,
            output: false,
        };
    };
    let text = percent_text(percent);
    let icon = level_icon(percent, muted, false);
    let tooltip = if muted {
        // TRANSLATORS: the Ilha's volume while muted, {volume} as "40%"
        gettext("Volume: {volume}, mudo")
    } else {
        // TRANSLATORS: the Ilha's volume, {volume} as "40%"
        gettext("Volume: {volume}")
    };
    Shown {
        tooltip: tooltip.replace("{volume}", &text),
        text,
        icon,
        muted,
        output: true,
    }
}

/// The volume, in percent, that `steps` of the wheel ask for (negative up, as GTK counts them):
/// 5% a step, up to 100% and no further; up does nothing from 100% or above. `None` to ask
/// nothing.
pub fn scrolled(output: Option<&Output>, steps: i32) -> Option<u32> {
    let percent = i64::from(output?.percent);
    let asked = percent - STEP * i64::from(steps);
    let asked = match steps < 0 {
        true if percent >= 100 => return None,
        true => asked.min(100),
        false => asked.max(0),
    };
    (asked != percent).then_some(asked as u32)
}

/// The mute a click of the middle button asks for: the other one. `None` without an output.
pub fn clicked(output: Option<&Output>) -> Option<bool> {
    output.map(|output| !output.muted)
}

/// Where the slider of the Ajustes rápidos stands for `output`, from 0 to 100: a volume another
/// program set above 100% stands at the end.
pub fn slider(output: Option<&Output>) -> f64 {
    output.map_or(0.0, |output| f64::from(output.percent.min(100)))
}

/// The volume, in percent, that the slider moved to `value` asks for; `None` to ask nothing:
/// without an output, or where it already stands.
pub fn slid(output: Option<&Output>, value: f64) -> Option<u32> {
    let asked = value.round().clamp(0.0, 100.0) as u32;
    (slider(Some(output?)) != f64::from(asked)).then_some(asked)
}

/// The name of the button that mutes, by what a click on it does.
pub fn mute_label(muted: bool) -> String {
    match muted {
        true => gettext("Ativar o som"),
        false => gettext("Silenciar"),
    }
}
