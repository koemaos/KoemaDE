//! The speed of the network the machine is using: the bytes each interface has carried
//! (`/proc/net/dev`, read as text) over the time that went by. Which interface counts is the
//! connection in use's, as NetworkManager reports it ([`crate::network::Primary`]).

use std::{collections::BTreeMap, time::Duration};

use super::{History, amount};
use crate::network::Primary;

/// The page of the Painel de Configurações that has the network's settings.
pub const PAGE: &str = "network";

/// The characters of the widest [`rate_text`], "123 kB/s": the width a label that shows it is
/// given, so it does not change size at each sample.
pub const RATE_WIDTH: usize = 8;

/// What one interface has carried since it came up, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counters {
    pub name: String,
    pub received: u64,
    pub sent: u64,
}

/// The interfaces as `text`, the contents of `/proc/net/dev`, lists them. A line that is not an
/// interface's is left out.
pub fn parse_net_dev(text: &str) -> Vec<Counters> {
    text.lines()
        .filter_map(|line| {
            // the name can touch the first number when it is as long as the kernel allows
            let (name, fields) = line.split_once(':')?;
            let mut fields = fields.split_whitespace();
            Some(Counters {
                name: name.trim().to_owned(),
                received: fields.next()?.parse().ok()?,
                // the ninth: eight counters of what came in come first
                sent: fields.nth(7)?.parse().ok()?,
            })
        })
        .collect()
}

/// Whether the name is one of an interface that programs make (the loopback, containers, virtual
/// machines, bridges, tunnels) and not a card.
pub fn is_virtual(name: &str) -> bool {
    name == "lo"
        || ["docker", "veth", "virbr", "br-", "tun", "tap"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// What the kernel says an interface is, from `/sys/class/net/<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    /// A card: there is a device behind it, and its name is not a made one's.
    pub physical: bool,
    pub wireless: bool,
}

/// The interface `name`; `has_device`: `/sys/class/net/<name>/device` exists (a made interface
/// has none), `has_wireless`: so does `wireless`.
pub fn link(name: &str, has_device: bool, has_wireless: bool) -> Link {
    Link {
        name: name.to_owned(),
        physical: has_device && !is_virtual(name),
        wireless: has_wireless,
    }
}

/// Which interfaces are the one in use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Wanted {
    /// Every card: when there is no way to tell which is in use.
    #[default]
    Physical,
    /// The cards that are not wireless.
    Wired,
    Wifi,
    /// This one, whatever it is: NetworkManager's name of the connection's device.
    Named(String),
}

impl Wanted {
    /// What the connection in use carries its traffic on: a cable, a radio, or something the
    /// Shell cannot tell the interface of (a bridge, a modem, a VPN), where all the cards count.
    pub fn of(primary: Primary) -> Self {
        match primary {
            Primary::Wired => Self::Wired,
            Primary::Wifi => Self::Wifi,
            Primary::Other | Primary::None => Self::Physical,
        }
    }

    fn takes(&self, name: &str, links: &[Link]) -> bool {
        if let Self::Named(wanted) = self {
            return wanted == name;
        }
        links
            .iter()
            .find(|link| link.name == name)
            .is_some_and(|link| match self {
                Self::Physical => link.physical,
                Self::Wired => link.physical && !link.wireless,
                Self::Wifi => link.physical && link.wireless,
                Self::Named(_) => false,
            })
    }
}

/// Bytes per second, in and out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    pub down: f64,
    pub up: f64,
}

/// The bytes in and out of each interface, by name.
type Carried = BTreeMap<String, (u64, u64)>;

/// The speed of the network in use. Feed it `/proc/net/dev` and the interfaces at each sample.
#[derive(Debug, Clone, Default)]
pub struct Speed {
    /// When every interface was last read, and what each had carried.
    previous: Option<(Duration, Carried)>,
    /// The last figure; `None` at the start, and when there is no interface to measure. It
    /// stays while a sample is thrown away.
    pub rate: Option<Rate>,
    /// `rate` at each sample that gave one, in bytes per second.
    pub down: History,
    pub up: History,
    /// The interfaces the last sample counted, each as `links` told it: none when nothing was in
    /// use, one when it is known which, or the cards together.
    pub interfaces: Vec<Link>,
}

impl Speed {
    /// The interfaces in `counters`, read at `now` (any clock that does not go back, from any
    /// start); `links` says what each is, and `wanted` which count.
    ///
    /// Each interface is compared with its own earlier reading, whether it counts or not, so a
    /// card that is plugged in or is chosen in place of another adds only what it carried since
    /// the sample before, never what it carried before the shell saw it. A counter that went back
    /// (the interface restarted) throws the sample away: no negative figure, no peak.
    pub fn sample(&mut self, now: Duration, counters: &[Counters], links: &[Link], wanted: &Wanted) {
        let read: BTreeMap<_, _> = (counters.iter())
            .map(|each| (each.name.clone(), (each.received, each.sent)))
            .collect();
        let before = self.previous.replace((now, read));
        let counted: Vec<_> = counters
            .iter()
            .filter(|each| wanted.takes(&each.name, links))
            .collect();
        self.interfaces = (counted.iter())
            .map(|each| {
                (links.iter().find(|link| link.name == each.name))
                    .cloned()
                    .unwrap_or_else(|| link(&each.name, false, false))
            })
            .collect();
        if counted.is_empty() {
            self.rate = None;
            return;
        }
        let Some((then, before)) = before else {
            return;
        };
        let (mut down, mut up, mut measured) = (0, 0, false);
        for each in counted {
            let Some(&(received, sent)) = before.get(&each.name) else {
                continue;
            };
            let (Some(received), Some(sent)) =
                (each.received.checked_sub(received), each.sent.checked_sub(sent))
            else {
                return;
            };
            (down, up, measured) = (down + received, up + sent, true);
        }
        if !measured {
            self.rate = None;
            return;
        }
        let Some(seconds) = now
            .checked_sub(then)
            .map(|time| time.as_secs_f64())
            .filter(|time| *time > 0.0)
        else {
            return;
        };
        let rate = Rate {
            down: down as f64 / seconds,
            up: up as f64 / seconds,
        };
        self.rate = Some(rate);
        self.down.push(rate.down);
        self.up.push(rate.up);
    }
}

/// `bytes_per_second` as "950 B/s", "1,5 kB/s", "112 MB/s" or "1,3 GB/s": three digits at most,
/// never wider than [`RATE_WIDTH`], with the decimal mark of the language.
pub fn rate_text(bytes_per_second: f64) -> String {
    let (number, unit) = amount(bytes_per_second.max(0.0));
    format!("{number} {unit}/s")
}
