//! What the Widgets of the processor and memory and of the network speed, and the Painéis they
//! open, say: the numbers of [`super::Sampler`] as the text a screen shows and a screen reader
//! reads. No screen here; [`super::view`] draws what this says.

use gettextrs::{gettext, ngettext};

use super::{
    Sampler, bytes_pair,
    network::{Link, rate_text},
    percent_text,
};
use crate::network::Primary;

/// What stands in place of a figure that is not there yet: an en dash.
pub const NO_FIGURE: &str = "\u{2013}";

/// The use, in percent, from which a figure turns to the warning colour, once it has held for
/// [`ALARM_SAMPLES`] samples.
pub const ALARM: f64 = 90.0;
/// The use a figure in warning must fall under to be calm again: a margin under [`ALARM`], so a
/// figure that hovers around the limit does not blink.
pub const ALARM_OFF: f64 = 80.0;
/// How many samples in a row hold the use at [`ALARM`] before the warning shows: six seconds at
/// the Shell's interval.
pub const ALARM_SAMPLES: usize = 3;

/// Whether a figure whose last samples are `values` (oldest first) is in warning, given whether it
/// was before. It comes on after [`ALARM_SAMPLES`] samples at [`ALARM`] or more, and goes off only
/// under [`ALARM_OFF`].
pub fn alarming(values: &[f64], was: bool) -> bool {
    let Some(last) = values.last() else {
        return false;
    };
    if was {
        return *last >= ALARM_OFF;
    }
    values.len() >= ALARM_SAMPLES
        && values[values.len() - ALARM_SAMPLES..]
            .iter()
            .all(|value| *value >= ALARM)
}

/// What the Widget of the processor and the memory shows.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuMemory {
    /// "23%", or [`NO_FIGURE`] before the first.
    pub cpu: String,
    pub memory: String,
    pub cpu_alarm: bool,
    pub memory_alarm: bool,
    /// The same in words, for the mouse and for a screen reader.
    pub tooltip: String,
}

/// The Widget's text from `sampler`, given which of its two figures were in warning.
pub fn cpu_memory(sampler: &Sampler, was: (bool, bool)) -> CpuMemory {
    let cpu_alarm = alarming(&sampler.cpu.history.values(), was.0);
    let memory_alarm = alarming(&sampler.memory_history.values(), was.1);
    let cpu = sampler.cpu.percent.map(percent_text);
    let memory = sampler.memory.map(|memory| percent_text(memory.percent()));
    let tooltip = match (&cpu, &sampler.memory) {
        (Some(cpu), Some(memory)) => {
            let (used_text, total_text) = bytes_pair(memory.used, memory.total);
            let mut text = gettext("Processador {cpu}, memória {memory} ({used} de {total})")
                .replace("{cpu}", cpu)
                .replace("{memory}", &percent_text(memory.percent()))
                .replace("{used}", &used_text)
                .replace("{total}", &total_text);
            if cpu_alarm || memory_alarm {
                text += &gettext(". Uso alto.");
            }
            text
        }
        _ => gettext("Medindo o uso do processador e da memória"),
    };
    CpuMemory {
        cpu: cpu.unwrap_or_else(|| NO_FIGURE.to_owned()),
        memory: memory.unwrap_or_else(|| NO_FIGURE.to_owned()),
        cpu_alarm,
        memory_alarm,
        tooltip,
    }
}

/// The Widget with figures that stand still, for the preview of the Ilha in the Painel de
/// Configurações, which never asks the machine.
pub fn sample_cpu_memory() -> CpuMemory {
    CpuMemory {
        cpu: "23%".to_owned(),
        memory: "58%".to_owned(),
        cpu_alarm: false,
        memory_alarm: false,
        tooltip: gettext("Processador e memória"),
    }
}

/// What the Widget of the network speed shows.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkSpeed {
    /// "1,5 MB/s", or [`NO_FIGURE`] while it is being measured.
    pub down: String,
    pub up: String,
    /// There is no network in use: the Widget says so, calmly, in place of the rates.
    pub calm: bool,
    pub tooltip: String,
}

/// The same for the network speed.
pub fn sample_network_speed() -> NetworkSpeed {
    NetworkSpeed {
        down: rate_text(1_500_000.0),
        up: rate_text(120_000.0),
        calm: false,
        tooltip: gettext("Velocidade da rede"),
    }
}

/// What the network in use is called: the interface or interfaces, and what kind they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    /// "enp3s0", or several of them joined.
    pub name: String,
    /// "Cabo", "Wi-Fi", or both.
    pub kind: String,
    /// Whether every one of them is a radio: the icon of the kind is a radio's, and a cable's
    /// otherwise.
    pub wireless: bool,
}

/// What `links`, the interfaces the speed counts, are: `None` for none.
pub fn interface(links: &[Link]) -> Option<Interface> {
    if links.is_empty() {
        return None;
    }
    let wireless = links.iter().filter(|link| link.wireless).count();
    let kind = match wireless {
        0 => gettext("Cabo"),
        n if n == links.len() => gettext("Wi-Fi"),
        _ => gettext("Cabo e Wi-Fi"),
    };
    let names: Vec<_> = links.iter().map(|link| link.name.as_str()).collect();
    Some(Interface {
        name: names.join(", "),
        kind,
        wireless: wireless == links.len(),
    })
}

/// Whether `sampler`'s network is in use, as far as can be told, given the connection NetworkManager
/// calls the primary one (`None`: NetworkManager is not there to say).
fn in_use(sampler: &Sampler, primary: Option<Primary>) -> Option<bool> {
    if !sampler.sampled {
        return None;
    }
    if primary == Some(Primary::None) || (sampler.network.interfaces.is_empty()) {
        return Some(false);
    }
    // an interface is counted but the first rate is not there yet
    sampler.network.rate.map(|_| true)
}

/// The Widget's text from `sampler`, given the primary connection.
pub fn network_speed(sampler: &Sampler, primary: Option<Primary>) -> NetworkSpeed {
    match (in_use(sampler, primary), sampler.network.rate) {
        (Some(true), Some(rate)) => {
            let (down, up) = (rate_text(rate.down), rate_text(rate.up));
            let place = interface(&sampler.network.interfaces)
                .map_or(String::new(), |interface| format!(" ({})", interface.name));
            let tooltip = gettext("Descida {down}, subida {up}{interface}")
                .replace("{down}", &down)
                .replace("{up}", &up)
                .replace("{interface}", &place);
            NetworkSpeed {
                down,
                up,
                calm: false,
                tooltip,
            }
        }
        (Some(false), _) => NetworkSpeed {
            down: NO_FIGURE.to_owned(),
            up: NO_FIGURE.to_owned(),
            calm: true,
            tooltip: gettext("Sem rede em uso"),
        },
        _ => NetworkSpeed {
            down: NO_FIGURE.to_owned(),
            up: NO_FIGURE.to_owned(),
            calm: false,
            tooltip: gettext("Medindo a velocidade da rede"),
        },
    }
}

/// The processor in the Painel.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuPanel {
    /// "23%", or [`NO_FIGURE`].
    pub percent: String,
    /// "12 núcleos"; empty before the first sample.
    pub cores: String,
    /// The last [`super::HISTORY`] samples, in percent, oldest first.
    pub history: Vec<f64>,
}

pub fn cpu_panel(sampler: &Sampler) -> CpuPanel {
    let cores = sampler.cpu.cores.len();
    CpuPanel {
        percent: (sampler.cpu.percent).map_or_else(|| NO_FIGURE.to_owned(), percent_text),
        cores: match cores {
            0 => String::new(),
            n => ngettext("{n} núcleo", "{n} núcleos", n as u32).replace("{n}", &n.to_string()),
        },
        history: sampler.cpu.history.values(),
    }
}

/// The memory and the swap in the Painel.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryPanel {
    pub percent: String,
    /// What the bar fills, from 0 to 1.
    pub fraction: f64,
    /// "9,3 GB de 16 GB".
    pub used: String,
    pub swap: Option<SwapPanel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SwapPanel {
    pub fraction: f64,
    /// "512 MB de 4,0 GB".
    pub used: String,
}

/// `used` of `total`, as "9,3 GB de 16 GB".
fn of(used: u64, total: u64) -> String {
    let (used_text, total_text) = bytes_pair(used, total);
    gettext("{used} de {total}")
        .replace("{used}", &used_text)
        .replace("{total}", &total_text)
}

/// `None` before the first reading of the memory, or when it could not be read.
pub fn memory_panel(sampler: &Sampler) -> Option<MemoryPanel> {
    let memory = sampler.memory?;
    Some(MemoryPanel {
        percent: percent_text(memory.percent()),
        fraction: (memory.percent() / 100.0).clamp(0.0, 1.0),
        used: of(memory.used, memory.total),
        swap: (memory.swap_total > 0).then(|| SwapPanel {
            fraction: (memory.swap_percent() / 100.0).clamp(0.0, 1.0),
            used: of(memory.swap_used, memory.swap_total),
        }),
    })
}

/// The network speed in the Painel.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkPanel {
    pub down: String,
    pub up: String,
    /// The two series, in bytes per second, oldest first.
    pub down_history: Vec<f64>,
    pub up_history: Vec<f64>,
    /// What the top of the graph is, in bytes per second, and the same as text.
    pub ceiling: f64,
    pub ceiling_text: String,
    pub interface: Option<Interface>,
    /// There is no network in use.
    pub calm: bool,
}

/// The smallest top the graph of the network has: a trickle of a few kilobytes does not fill it.
pub const MIN_CEILING: f64 = 100_000.0;

/// The top of a graph of the network whose highest value is `peak`: 1, 2 or 5 times a power of ten,
/// with room over the peak, never under [`MIN_CEILING`].
pub fn ceiling(peak: f64) -> f64 {
    let wanted = (peak * 1.1).max(MIN_CEILING);
    let power = 10f64.powf(wanted.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|step| step * power)
        .find(|top| *top >= wanted)
        .expect("10 times the power is over any number of that power")
}

pub fn network_panel(sampler: &Sampler, primary: Option<Primary>) -> NetworkPanel {
    let shown = network_speed(sampler, primary);
    let (down_history, up_history) = (sampler.network.down.values(), sampler.network.up.values());
    let peak = (down_history.iter().chain(&up_history)).fold(0.0, |peak: f64, value| peak.max(*value));
    let ceiling = ceiling(peak);
    NetworkPanel {
        down: shown.down,
        up: shown.up,
        down_history,
        up_history,
        ceiling,
        ceiling_text: rate_text(ceiling),
        interface: interface(&sampler.network.interfaces),
        calm: shown.calm,
    }
}
