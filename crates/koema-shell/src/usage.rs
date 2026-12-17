//! What the machine is doing, for the Widgets of the processor, of the memory and of the network
//! speed: the numbers behind them, with no screen. What the kernel writes in `/proc/stat` and
//! `/proc/meminfo` is read here as text, so the tests feed it text of their own. The network speed
//! is [`network`]'s. None of it is sampled while nobody looks ([`Sampler`]); the files and the
//! timer are [`system`]'s, the one piece that touches the machine.

use std::{collections::BTreeMap, collections::VecDeque, time::Duration};

use gettextrs::gettext;

pub mod graph;
pub mod network;
pub mod shown;
pub mod system;
pub mod view;

/// How often the machine is sampled while somebody looks. The one place to change it.
pub const INTERVAL: Duration = Duration::from_secs(2);

/// The least the sampling interval may be, whatever the environment asks: under it the Shell would
/// read the files at every turn of its main loop and keep a core busy.
pub const MIN_INTERVAL: Duration = Duration::from_millis(50);

/// The sampling interval for what the environment says in milliseconds (`KOEMA_USAGE_INTERVAL_MS`,
/// which only a test or whoever starts the Shell sets): [`INTERVAL`] when it says nothing or not a
/// number, and never under [`MIN_INTERVAL`].
pub fn interval_from(milliseconds: Option<&str>) -> Duration {
    milliseconds
        .and_then(|ms| ms.trim().parse().ok())
        .map_or(INTERVAL, |ms| Duration::from_millis(ms).max(MIN_INTERVAL))
}

/// The model of the processor in the text of `/proc/cpuinfo`: the first `model name` line, with its
/// spaces gathered (some makers pad the name with them). `None` where there is no such line (some
/// boards write other keys) or it is empty.
pub fn cpu_model(cpuinfo: &str) -> Option<String> {
    let model = cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "model name").then(|| value.split_whitespace().collect::<Vec<_>>().join(" "))
    })?;
    (!model.is_empty()).then_some(model)
}

/// How many samples the history keeps: two minutes at [`INTERVAL`].
pub const HISTORY: usize = 60;

/// The last [`HISTORY`] values of a figure, for the Painel's graph.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History(VecDeque<f64>);

impl History {
    pub fn push(&mut self, value: f64) {
        if self.0.len() == HISTORY {
            self.0.pop_front();
        }
        self.0.push_back(value);
    }

    /// Oldest first.
    pub fn values(&self) -> Vec<f64> {
        self.0.iter().copied().collect()
    }
}

/// What `/proc/stat` counts for one processor, in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticks {
    /// Every state the processor was in.
    pub total: u64,
    /// The states it was doing nothing in: idle, and waiting for the disk.
    pub idle: u64,
}

/// What `/proc/stat` says of the processors: all of them together, and each by its number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub all: Ticks,
    pub cores: BTreeMap<u32, Ticks>,
}

/// One line of `/proc/stat`: user, nice, system, idle, iowait, irq, softirq and steal are
/// counted; the guest columns after them are already inside user and nice, and what a newer
/// kernel adds after those is left alone. An older kernel writes fewer: down to the first four.
fn ticks(fields: &str) -> Option<Ticks> {
    let counters = (fields.split_whitespace().take(8))
        .map(|field| field.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    (counters.len() >= 4).then(|| Ticks {
        total: counters.iter().sum(),
        idle: counters[3] + counters.get(4).copied().unwrap_or(0),
    })
}

/// The processors as `text`, the contents of `/proc/stat`, says; `None` without the line of all
/// of them. A line of one core that cannot be read leaves out that core only.
pub fn parse_stat(text: &str) -> Option<Stat> {
    let mut all = None;
    let mut cores = BTreeMap::new();
    for line in text.lines() {
        let Some((name, fields)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        match name.strip_prefix("cpu") {
            Some("") => all = ticks(fields),
            Some(number) => {
                if let (Ok(number), Some(read)) = (number.parse(), ticks(fields)) {
                    cores.insert(number, read);
                }
            }
            None => {}
        }
    }
    Some(Stat { all: all?, cores })
}

/// How much of the time between two readings was not idle, in percent; `None` when no ticks
/// went by, or the counters went back.
fn busy(before: Ticks, now: Ticks) -> Option<f64> {
    let total = now.total.checked_sub(before.total).filter(|total| *total > 0)?;
    // the idle can step back (waiting for the disk is known to) and then grow past the total
    let idle = now.idle.saturating_sub(before.idle).min(total);
    Some((total - idle) as f64 * 100.0 / total as f64)
}

/// The processor in use. Feed it `/proc/stat` at each sample.
#[derive(Debug, Clone, Default)]
pub struct Cpu {
    previous: Option<Stat>,
    /// All the cores, in percent; `None` until two readings have been compared. The last
    /// figure stays while the counters do not move or no reading comes.
    pub percent: Option<f64>,
    /// Each core in percent, in the order of their numbers; a core that is missing from either
    /// reading is left out.
    pub cores: Vec<f64>,
    /// `percent` at each sample that gave one.
    pub history: History,
}

impl Cpu {
    /// A reading that is not `/proc/stat` is ignored. Counters that went back (a core taken
    /// offline) give no figure: the reading becomes the one the next is compared with.
    pub fn sample(&mut self, text: &str) {
        let Some(stat) = parse_stat(text) else {
            return;
        };
        if let Some(before) = &self.previous
            && let Some(percent) = busy(before.all, stat.all)
        {
            self.percent = Some(percent);
            self.history.push(percent);
            self.cores = (stat.cores.iter())
                .filter_map(|(number, now)| busy(*before.cores.get(number)?, *now))
                .collect();
        }
        self.previous = Some(stat);
    }
}

/// The memory in bytes, as `/proc/meminfo` says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    /// Never 0.
    pub total: u64,
    /// The total less what is available: what programs hold that cannot be given back at once.
    pub used: u64,
    /// 0 without swap.
    pub swap_total: u64,
    pub swap_used: u64,
}

impl Memory {
    pub fn percent(&self) -> f64 {
        self.used as f64 * 100.0 / self.total as f64
    }

    /// 0 without swap.
    pub fn swap_percent(&self) -> f64 {
        match self.swap_total {
            0 => 0.0,
            total => self.swap_used as f64 * 100.0 / total as f64,
        }
    }
}

/// The memory as `text`, the contents of `/proc/meminfo`, says; `None` without the total or
/// without what is available (the line a kernel before 3.14 lacks). No swap lines mean no swap.
pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let (mut total, mut available, mut swap_total, mut swap_free) = (None, None, None, None);
    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let slot = match name {
            "MemTotal" => &mut total,
            "MemAvailable" => &mut available,
            "SwapTotal" => &mut swap_total,
            "SwapFree" => &mut swap_free,
            _ => continue,
        };
        // kibibytes, written "kB"
        *slot = (value.split_whitespace().next())
            .and_then(|number| number.parse::<u64>().ok())
            .map(|kib| kib.saturating_mul(1024));
    }
    let (total, available) = (total.filter(|total| *total > 0)?, available?);
    let (swap_total, swap_free) = (swap_total.unwrap_or(0), swap_free.unwrap_or(0));
    Some(Memory {
        total,
        used: total.saturating_sub(available),
        swap_total,
        swap_used: swap_total.saturating_sub(swap_free),
    })
}

/// `percent` as "37%": a whole number between 0 and 100.
pub fn percent_text(percent: f64) -> String {
    // a NaN is 0 when cast
    format!("{}%", percent.clamp(0.0, 100.0).round() as u32)
}

const UNITS: [&str; 4] = ["B", "kB", "MB", "GB"];

/// `value`, in bytes, as a number of three digits at most and its unit. Rounded before the unit
/// is chosen, so 999 600 is "1,0 MB" and never "1000 kB".
fn amount(mut value: f64) -> (String, &'static str) {
    for (unit, name) in UNITS.iter().enumerate() {
        let tenths = (value * 10.0).round() as u64;
        let whole = value.round() as u64;
        let last = unit + 1 == UNITS.len();
        if unit > 0 && tenths < 100 {
            // TRANSLATORS: a number with one decimal, as {whole} and {tenth}: 1,5 in Portuguese
            // and Spanish, 1.5 in English. Only the mark between the two changes.
            let number = gettext("{whole},{tenth}")
                .replace("{whole}", &(tenths / 10).to_string())
                .replace("{tenth}", &(tenths % 10).to_string());
            return (number, name);
        }
        if whole < 1000 || last {
            return (whole.to_string(), name);
        }
        value /= 1000.0;
    }
    unreachable!("the last unit returns")
}

/// `bytes` as "950 B", "1,5 kB", "112 MB" or "8,0 GB": decimal units, three digits at most.
pub fn bytes_text(bytes: u64) -> String {
    let (number, unit) = amount(bytes as f64);
    format!("{number} {unit}")
}

/// `used` and `total`, both in bytes, as the two amounts of a line like "9,3 GB de 16 GB": the
/// fewest digits that still tell them apart.
///
/// Each reads as [`bytes_text`], three digits at most. When the two would read the same while
/// some memory is still free, both get one more decimal place ("15,6 GB" and "16,4 GB" where
/// "16 GB" and "16 GB" said nothing; "8,18 GB" and "8,20 GB" for 8,2 GB). When they still read the
/// same, the difference is less than half of the last place shown: it is full for whoever reads,
/// and both keep the first reading, as they do when `used` is the whole of `total`.
pub fn bytes_pair(used: u64, total: u64) -> (String, String) {
    let (used_text, total_text) = (bytes_text(used), bytes_text(total));
    if used_text != total_text || used >= total {
        return (used_text, total_text);
    }
    let (_, unit) = amount(total as f64);
    let step = UNITS.iter().position(|name| *name == unit).unwrap_or(0);
    if step == 0 {
        // bytes cannot be told finer
        return (used_text, total_text);
    }
    // one more than `total` shows, which is one decimal under ten units and none from ten on
    let places = if (total as f64 / 1000f64.powi(step as i32) * 10.0).round() < 100.0 {
        2
    } else {
        1
    };
    let (finer_used, finer_total) = (finer(used, step, places), finer(total, step, places));
    if finer_used == finer_total {
        return (used_text, total_text);
    }
    (format!("{finer_used} {unit}"), format!("{finer_total} {unit}"))
}

/// `bytes` in the unit `step` steps over bytes, with `places` decimal places.
fn finer(bytes: u64, step: usize, places: u32) -> String {
    let scale = 10u64.pow(places);
    let units = (bytes as f64 / 1000f64.powi(step as i32) * scale as f64).round() as u64;
    // the same mark as the one decimal of `amount`: only {tenth} is longer
    gettext("{whole},{tenth}")
        .replace("{whole}", &(units / scale).to_string())
        .replace(
            "{tenth}",
            &format!("{:0width$}", units % scale, width = places as usize),
        )
}

/// What the files the numbers come from say now, each as the text it holds; one that could not
/// be read is empty, and its figures are left out.
pub struct Readings<'a> {
    /// `/proc/stat`.
    pub stat: &'a str,
    /// `/proc/meminfo`.
    pub meminfo: &'a str,
    /// `/proc/net/dev`.
    pub net_dev: &'a str,
    /// What each interface is, from `/sys/class/net`.
    pub links: &'a [network::Link],
}

/// The processor, the memory and the network speed, sampled every `interval` but only while
/// somebody looks: a Widget on a bar, a Painel that is open. Without them there is nothing to
/// wake for ([`Sampler::next`] is `None`) and what was measured is forgotten, since it would say
/// nothing of the time they come back.
///
/// Time is the caller's, from any clock that does not go back: [`system::Source`] gives it its
/// own, and a test its.
#[derive(Debug, Clone)]
pub struct Sampler {
    interval: Duration,
    consumers: u32,
    next: Option<Duration>,
    wanted: network::Wanted,
    /// Whether a sample has been taken since somebody started looking: a figure is missing before
    /// it because it is not there yet, and after it because there is nothing to measure.
    pub sampled: bool,
    pub cpu: Cpu,
    /// `None` until a sample, or when `/proc/meminfo` could not be read.
    pub memory: Option<Memory>,
    /// The memory in use at each sample, in percent.
    pub memory_history: History,
    pub network: network::Speed,
}

impl Sampler {
    /// Nobody looking yet; `interval` is [`INTERVAL`] in the Shell.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            consumers: 0,
            next: None,
            wanted: network::Wanted::default(),
            sampled: false,
            cpu: Cpu::default(),
            memory: None,
            memory_history: History::default(),
            network: network::Speed::default(),
        }
    }

    /// One more looks, from `now`. The first starts from nothing and asks for a sample at once,
    /// the reading the next is compared with.
    pub fn acquire(&mut self, now: Duration) {
        if self.consumers == 0 {
            *self = Self {
                wanted: std::mem::take(&mut self.wanted),
                next: Some(now),
                ..Self::new(self.interval)
            };
        }
        self.consumers += 1;
    }

    /// One looks no more. The last to go turns the sampling off.
    pub fn release(&mut self) {
        self.consumers = self.consumers.saturating_sub(1);
        if self.consumers == 0 {
            self.next = None;
        }
    }

    pub fn consumers(&self) -> u32 {
        self.consumers
    }

    /// How long between two samples.
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// When the next sample is due; `None` while nobody looks, and then no timer should run.
    pub fn next(&self) -> Option<Duration> {
        self.next
    }

    /// Which interfaces are the network in use ([`network::Wanted::of`] the connection's type).
    /// It counts from the next sample on.
    pub fn set_wanted(&mut self, wanted: network::Wanted) {
        self.wanted = wanted;
    }

    /// Samples at `now`. The next is due one interval later, not at a multiple of it: a clock
    /// that jumped (a long stall) gives this one sample, not the ones it skipped.
    pub fn sample(&mut self, now: Duration, readings: &Readings) {
        self.sampled = true;
        self.cpu.sample(readings.stat);
        self.memory = parse_meminfo(readings.meminfo);
        if let Some(memory) = &self.memory {
            self.memory_history.push(memory.percent());
        }
        let counters = network::parse_net_dev(readings.net_dev);
        self.network.sample(now, &counters, readings.links, &self.wanted);
        if self.consumers > 0 {
            self.next = Some(now + self.interval);
        }
    }
}
