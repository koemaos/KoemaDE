//! The Ilha's volume Widget: what it shows of the default output's volume and mute, as the
//! sound server reports them ([`pulse`]), and what the wheel and a click ask it for. Its view is
//! [`crate::zones::island_volume`].

use gettextrs::gettext;

use crate::notifications::cut;

pub mod pulse;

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
    /// The server's name for it: what the setters take. Data, never shown and never cut.
    pub name: String,
    /// What the page shows: the server's description, cut, as plain text; the name when the
    /// server gives none.
    pub description: String,
    /// Its loudest channel's volume, in percent; above 100 when another program set it so.
    pub percent: u32,
    pub muted: bool,
    /// Whether it is the one the server uses by default.
    pub default: bool,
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

/// The row of the stream `index`. Never `None`: a stream without `application.name` is named by
/// its `media.name`, and with neither by "Aplicativo", since it does make sound. A stream whose
/// volume cannot be written stays, not adjustable. A paused stream stays too: the row goes when
/// the stream ends, as the server tells.
pub fn app(index: u32, stream: Stream, channels: &[u32], muted: bool) -> App {
    let named = |name: Option<&str>| name.map(text).filter(|name| !name.is_empty());
    let name = named(stream.name).or_else(|| named(stream.media_name));
    App {
        index,
        // TRANSLATORS: the name of a program that plays sound and gives none
        name: name.unwrap_or_else(|| gettext("Aplicativo")),
        icon: (stream.icon_name.filter(|icon| safe_icon(icon)))
            .map_or_else(|| FALLBACK_ICON.to_owned(), str::to_owned),
        percent: percent(channels.iter().copied().max().unwrap_or(0)),
        muted,
        adjustable: stream.has_volume && stream.volume_writable,
    }
}

/// `text` from the server as one line of plain text: control characters become spaces, the
/// ends are trimmed, and it is cut to [`MAX_NAME`].
fn text(text: &str) -> String {
    let line: String = (text.chars())
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect();
    cut(line.trim(), MAX_NAME)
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

/// What the Som page lists: outputs, inputs and the streams of sound, as the server last told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mixer {
    /// Whether the server answers: `None` until the first connection is made or fails, so the
    /// page tells a server with nothing listed from no server, and says neither too soon.
    pub server: Option<bool>,
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub apps: Vec<App>,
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
    /// Whether there is an output: without one the Widget is dimmed, and the wheel and a click
    /// do nothing.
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
    let text = format!("{percent}%");
    let (icon, tooltip) = if muted {
        // TRANSLATORS: the Ilha's volume while muted, {volume} as "40%"
        ("audio-volume-muted-symbolic", gettext("Volume: {volume}, mudo"))
    } else {
        let icon = match percent {
            0 => "audio-volume-muted-symbolic",
            1..34 => "audio-volume-low-symbolic",
            34..67 => "audio-volume-medium-symbolic",
            _ => "audio-volume-high-symbolic",
        };
        // TRANSLATORS: the Ilha's volume, {volume} as "40%"
        (icon, gettext("Volume: {volume}"))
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

/// The mute a click asks for: the other one. `None` without an output.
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
