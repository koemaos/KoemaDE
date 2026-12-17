//! The Monitores page: Koema Comp's answers say which monitors are plugged in and what each
//! offers, `koema-comp.toml`'s `[[arrangement]]` says how they are laid out. The page writes the
//! set's entry whole. Unlike the other pages it has no option cards: its view
//! (`src/monitors_view.rs`) draws [`Monitors`] and gives it each [`Change`].
//!
//! Positions and sizes are integer logical pixels, as Koema Comp lays monitors out
//! ([`logical_size`]), so a monitor that touches another never overlaps it on screen.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use koema_config::{
    FileError, Model,
    koema_comp::{Arrangement, KoemaComp, Mode, Monitor, MonitorId, logical_size, turned},
    toml_edit::{ArrayOfTables, Item, Table},
};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::{Dimmed, Lead, Page};

pub const ID: &str = "monitors";
/// How long a change of resolution, refresh rate, rotation, place or on and off waits for
/// confirmation.
pub const CONFIRMATION: Duration = Duration::from_secs(15);

/// [`CONFIRMATION`], or the seconds of `KOEMA_CONFIRMATION_SECS`: for the tests that start the
/// Painel, whose own clock the machine's load can run past before the test looks at the question.
fn confirmation() -> Duration {
    (std::env::var("KOEMA_CONFIRMATION_SECS").ok())
        .and_then(|secs| secs.parse().ok())
        .map_or(CONFIRMATION, Duration::from_secs)
}
const ARRANGEMENT: &[&str] = &["arrangement"];
/// The drawing's room around the monitors, in its pixels.
const MARGIN: f64 = 16.0;
/// How far down a monitor's drawing its own two lines of text (its name and its resolution, from
/// 22 and 40 px down, in 13 px type) reach, with a little room under them.
pub const LABEL_HEIGHT: f64 = 52.0;

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Dispositivos"),
        icon: "video-display-symbolic",
        name: gettext("Monitores"),
        about: gettext("Onde cada monitor fica, o tamanho e a escala da imagem."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// Where the Painel de Configurações runs, as Koema Comp's `session` answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// No Koema Comp to ask.
    Outside,
    /// Koema Comp is a window in another session: only the scale applies.
    Window,
    RealSession,
}

/// A monitor of Koema Comp's `outputs` answer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Output {
    pub connector: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    /// As Koema Comp tells it apart; written as it came.
    #[serde(deserialize_with = "monitor_id")]
    pub id: MonitorId,
    pub enabled: bool,
    pub modes: Vec<OutputMode>,
    pub current_mode: Option<usize>,
    pub logical: Option<Logical>,
    pub scale: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct OutputMode {
    pub width: i32,
    pub height: i32,
    pub refresh_mhz: i32,
    pub preferred: bool,
}

/// Where Koema Comp has a monitor that is on.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Logical {
    pub x: i32,
    pub y: i32,
}

fn monitor_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<MonitorId, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Edid {
            make: String,
            model: String,
            serial: String,
        },
        Connector {
            connector: String,
        },
    }
    Ok(match Id::deserialize(deserializer)? {
        Id::Edid { make, model, serial } => MonitorId::Edid { make, model, serial },
        Id::Connector { connector } => MonitorId::Connector(connector),
    })
}

/// A monitor plugged in, as the page shows and writes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub output: Output,
    /// Its `[[arrangement.monitor]]`.
    pub monitor: Monitor,
    /// The automatic scale Koema Comp has for a size, which only Koema Comp computes.
    automatic: Option<((i32, i32), f64)>,
}

/// The mode `output` shows now.
fn current(output: &Output) -> Option<&OutputMode> {
    output.current_mode.and_then(|index| output.modes.get(index))
}

impl Screen {
    fn new(output: &Output, monitor: Option<&Monitor>, automatic: Option<((i32, i32), f64)>) -> Self {
        let current = current(output);
        let monitor = monitor.cloned().unwrap_or_else(|| Monitor {
            id: output.id.clone(),
            enabled: output.enabled,
            x: output.logical.map_or(0, |logical| logical.x),
            y: output.logical.map_or(0, |logical| logical.y),
            mode: current.filter(|mode| !mode.preferred).map(|mode| Mode {
                width: mode.width,
                height: mode.height,
                refresh: Some(mode.refresh_mhz),
            }),
            scale: None,
            rotation: 0,
            mirror: None,
        });
        Self {
            output: output.clone(),
            monitor,
            automatic,
        }
    }

    /// Its make and model, or its connector when it does not say them.
    pub fn name(&self) -> String {
        let given = |field: &str| !field.is_empty() && field != "Unknown";
        match (&self.output.make, &self.output.model) {
            (make, model) if given(make) && given(model) => format!("{make} {model}"),
            _ => self.output.connector.clone(),
        }
    }

    /// The mode chosen, of those it offers: width, height and refresh rate in mHz.
    pub fn mode(&self) -> (i32, i32, i32) {
        let modes = &self.output.modes;
        let wanted = self.monitor.mode.and_then(|wanted| {
            let sized = modes
                .iter()
                .filter(|mode| (mode.width, mode.height) == (wanted.width, wanted.height));
            match wanted.refresh {
                Some(refresh) => sized.min_by_key(|mode| (mode.refresh_mhz - refresh).abs()),
                None => sized.into_iter().next(),
            }
        });
        wanted
            .or_else(|| modes.iter().find(|mode| mode.preferred))
            .or(modes.first())
            .map_or((0, 0, 0), |mode| (mode.width, mode.height, mode.refresh_mhz))
    }

    /// The resolutions it offers, in its order.
    pub fn resolutions(&self) -> Vec<(i32, i32)> {
        let mut sizes = Vec::new();
        for mode in &self.output.modes {
            if !sizes.contains(&(mode.width, mode.height)) {
                sizes.push((mode.width, mode.height));
            }
        }
        sizes
    }

    /// The refresh rates it offers at the resolution chosen, in mHz.
    pub fn refresh_rates(&self) -> Vec<i32> {
        self.rates_at(self.mode().0, self.mode().1)
    }

    fn rates_at(&self, width: i32, height: i32) -> Vec<i32> {
        let mut rates = Vec::new();
        for mode in &self.output.modes {
            if (mode.width, mode.height) == (width, height) && !rates.contains(&mode.refresh_mhz) {
                rates.push(mode.refresh_mhz);
            }
        }
        rates
    }

    /// Its size in logical pixels, as the user sees it: width and height swap on a quarter turn.
    pub fn size(&self) -> (i32, i32) {
        let (width, height, _) = self.mode();
        // shortcut: an automatic scale Koema Comp has not computed yet (another mode, a monitor
        // off) is taken as 1, the largest a monitor can be: at worst a gap until the page is
        // read again, never an overlap. Exact once Koema Comp's answer gives the physical size.
        let scale = self.monitor.scale.unwrap_or(match self.automatic {
            Some((size, scale)) if size == (width, height) => scale,
            _ => 1.0,
        });
        let (turned_width, turned_height) = turned((width, height), self.monitor.rotation);
        logical_size(turned_width, turned_height, scale)
    }

    fn rect(&self) -> Rect {
        let (w, h) = self.size();
        Rect {
            x: self.monitor.x,
            y: self.monitor.y,
            w,
            h,
        }
    }
}

/// A change the user makes on the page, to the monitor at that index of [`Monitors::layout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// Dragged to there, in logical pixels: snapped against the others.
    Place {
        monitor: usize,
        x: i32,
        y: i32,
    },
    Resolution {
        monitor: usize,
        width: i32,
        height: i32,
    },
    Refresh {
        monitor: usize,
        mhz: i32,
    },
    /// `None`: automatic.
    Scale {
        monitor: usize,
        scale: Option<f64>,
    },
    /// Degrees clockwise: 0, 90, 180 or 270.
    Rotation {
        monitor: usize,
        rotation: u16,
    },
    Enabled {
        monitor: usize,
        on: bool,
    },
    /// Shows the picture of the monitor at that index of [`Monitors::layout`], one of
    /// [`Monitors::mirror_choices`]; `None`: a monitor of its own again.
    Mirror {
        monitor: usize,
        of: Option<usize>,
    },
}

/// How the monitors' logical pixels map to the drawing's: `drawing = logical * factor + d`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub factor: f64,
    pub dx: f64,
    pub dy: f64,
}

/// A monitor in the drawing, in its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    /// Its index in [`Monitors::layout`].
    pub monitor: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub name: String,
    /// For a mirror, which monitor it mirrors.
    pub resolution: String,
    /// A mirror is drawn inside its source's rectangle: it has no place of its own.
    pub mirror: bool,
}

/// The page: the monitors plugged in, the set's arrangement and the change waiting for
/// confirmation.
#[derive(Debug, Clone)]
pub struct Monitors {
    dir: PathBuf,
    pub place: Place,
    /// Every monitor plugged in, on or off, in Koema Comp's order.
    pub layout: Vec<Screen>,
    /// Why nothing can be changed here now.
    pub dimmed: Option<Dimmed>,
    outputs: Vec<Output>,
    /// Each output's automatic scale for a size, as far as Koema Comp's answer tells.
    automatic: Vec<Option<((i32, i32), f64)>>,
    /// The monitors whose scale the file chose when Koema Comp answered.
    explicit: Vec<MonitorId>,
    pending: Option<Pending>,
}

/// A change written and waiting for confirmation.
#[derive(Debug, Clone)]
struct Pending {
    /// The set's `[[arrangement]]` as the file had it before, `None` for none.
    previous: Option<Table>,
    deadline: Instant,
}

impl Monitors {
    /// The page for `dir`, with Koema Comp's `session` and `outputs` answers (`None` without one).
    pub fn read(dir: &Path, session: Option<Value>, outputs: Option<Value>) -> Self {
        Self::asked(dir, session, outputs, &[])
    }

    /// Takes Koema Comp's new answers, asked again: monitors plugged in or out, a change applied.
    /// The change waiting for confirmation still waits.
    pub fn answered(&mut self, session: Option<Value>, outputs: Option<Value>) {
        let mut new = Self::asked(&self.dir, session, outputs, &self.explicit);
        new.pending = self.pending.take();
        *self = new;
    }

    /// The page with the answers, `explicit` the monitors whose scale the file chose at the
    /// answers before: Koema Comp may answer before it read the file that made it automatic, so
    /// its scale for them is not yet the automatic one.
    fn asked(dir: &Path, session: Option<Value>, outputs: Option<Value>, explicit: &[MonitorId]) -> Self {
        let place = match session.as_ref().and_then(|s| s.get("mode")?.as_str()) {
            Some("window") => Place::Window,
            Some(_) => Place::RealSession,
            None => Place::Outside,
        };
        let outputs = outputs.and_then(|outputs| Vec::<Output>::deserialize(outputs).ok());
        let (place, outputs) = match outputs {
            Some(outputs) if place != Place::Outside => (place, outputs),
            _ => (Place::Outside, Vec::new()),
        };
        let mut monitors = Self {
            dir: dir.to_owned(),
            place,
            layout: Vec::new(),
            dimmed: None,
            outputs,
            automatic: Vec::new(),
            explicit: Vec::new(),
            pending: None,
        };
        monitors.reload();
        // the scale Koema Comp has for a monitor the file leaves automatic is the automatic one
        // for the mode it shows; it is kept when the page writes and reads the file again
        monitors.automatic = monitors
            .layout
            .iter()
            .map(|screen| {
                let output = &screen.output;
                match (screen.monitor.scale, current(output), output.scale) {
                    (None, Some(mode), Some(scale)) if !explicit.contains(&output.id) => {
                        Some(((mode.width, mode.height), scale))
                    }
                    _ => None,
                }
            })
            .collect();
        monitors.explicit = monitors
            .layout
            .iter()
            .filter(|screen| screen.monitor.scale.is_some())
            .map(|screen| screen.output.id.clone())
            .collect();
        monitors.reload();
        monitors
    }

    /// Reads the file again: after a change by hand, and after the page writes it.
    pub fn reload(&mut self) {
        if self.place == Place::Outside {
            self.dimmed = Some(Dimmed {
                why: gettext(
                    "Fora do Koema Comp o Painel de Configurações não sabe quais monitores há: \
                     esta página só vale dentro dele.",
                ),
                leads_to: None,
            });
            return;
        }
        let file = koema_config::file_in(&self.dir, KoemaComp::FILE);
        let loaded = koema_config::load(&self.dir, &KoemaComp::default());
        let document = koema_config::document(&file);
        let (_, in_error) = crate::key_state(&document, &file, &[]);
        self.dimmed = match document {
            Err(_) => in_error,
            // an entry in error leaves none read: writing would lose the user's
            Ok(document)
                if document
                    .get("arrangement")
                    .and_then(Item::as_array_of_tables)
                    .map_or(0, |tables| tables.len())
                    != loaded.config.arrangement.len() =>
            {
                Some(Dimmed {
                    why: gettext("O arranjo no arquivo tem um erro e não é mudado até ser corrigido."),
                    leads_to: Some(Lead::File(file.clone())),
                })
            }
            Ok(_) => None,
        };
        let ids: Vec<MonitorId> = self.outputs.iter().map(|o| o.id.clone()).collect();
        let entry = loaded.config.arrangement_of(&ids);
        self.layout = self
            .outputs
            .iter()
            .enumerate()
            .map(|(index, output)| {
                Screen::new(
                    output,
                    entry.and_then(|entry| entry.monitor(&output.id)),
                    self.automatic.get(index).copied().flatten(),
                )
            })
            .collect();
    }

    /// What does not apply here, in a sentence: in the window mode.
    pub fn notice(&self) -> Option<String> {
        (self.place == Place::Window).then(|| {
            gettext(
                "No modo janela os monitores são partes da janela: aqui só a escala vale. \
                 Resolução, taxa de atualização, posição e desligar valem na sessão real.",
            )
        })
    }

    /// Whether only the scale can change: resolution, refresh rate, place and on and off are
    /// fixed.
    pub fn fixed(&self) -> bool {
        self.place == Place::Window
    }

    /// The index of the monitor `monitor` mirrors, if it does.
    pub fn mirrored(&self, monitor: usize) -> Option<usize> {
        let source = self.layout[monitor].monitor.mirror.as_ref()?;
        self.layout.iter().position(|screen| screen.monitor.id == *source)
    }

    /// The monitors `monitor` can mirror: those on that are not mirrors, unless `monitor` is
    /// itself mirrored by another, which a monitor that is on its own to show cannot be.
    pub fn mirror_choices(&self, monitor: usize) -> Vec<usize> {
        let id = &self.layout[monitor].monitor.id;
        let is_source = self
            .layout
            .iter()
            .any(|screen| screen.monitor.mirror.as_ref() == Some(id));
        if is_source || !self.layout[monitor].monitor.enabled {
            return Vec::new();
        }
        (0..self.layout.len())
            .filter(|&index| {
                let other = &self.layout[index].monitor;
                index != monitor && other.enabled && other.mirror.is_none()
            })
            .collect()
    }

    /// Whether the monitor can be turned off, or why not.
    pub fn can_turn_off(&self, monitor: usize) -> Result<(), String> {
        let others_on = self.layout.iter().enumerate().any(|(index, screen)| {
            index != monitor && screen.monitor.enabled && screen.monitor.mirror.is_none()
        });
        match others_on {
            true => Ok(()),
            false => Err(gettext("É o único monitor ligado.")),
        }
    }

    /// The monitors that are on and have a place, by index: a mirror has none.
    fn rects(&self) -> Vec<(usize, Rect)> {
        self.layout
            .iter()
            .enumerate()
            .filter(|(_, screen)| screen.monitor.enabled && screen.monitor.mirror.is_none())
            .map(|(index, screen)| (index, screen.rect()))
            .collect()
    }

    /// The monitors that are on, centred in a drawing `width` by `height` as large as fits.
    pub fn fit(&self, width: f64, height: f64) -> Fit {
        let rects = self.rects();
        let (Some(left), Some(top), Some(right), Some(bottom)) = (
            rects.iter().map(|(_, r)| r.x).min(),
            rects.iter().map(|(_, r)| r.y).min(),
            rects.iter().map(|(_, r)| r.x + r.w).max(),
            rects.iter().map(|(_, r)| r.y + r.h).max(),
        ) else {
            return Fit {
                factor: 1.0,
                dx: 0.0,
                dy: 0.0,
            };
        };
        let (w, h) = (f64::from(right - left), f64::from(bottom - top));
        let factor = ((width - 2.0 * MARGIN) / w)
            .min((height - 2.0 * MARGIN) / h)
            .max(f64::MIN_POSITIVE);
        Fit {
            factor,
            dx: (width - w * factor) / 2.0 - f64::from(left) * factor,
            dy: (height - h * factor) / 2.0 - f64::from(top) * factor,
        }
    }

    /// The monitors that are on, drawn by `fit`, with their name and resolution.
    pub fn drawn(&self, fit: &Fit) -> Vec<Drawn> {
        let mut drawn: Vec<Drawn> = self
            .rects()
            .into_iter()
            .map(|(index, r)| {
                let screen = &self.layout[index];
                let (width, height, _) = screen.mode();
                let (width, height) = turned((width, height), screen.monitor.rotation);
                Drawn {
                    monitor: index,
                    x: f64::from(r.x) * fit.factor + fit.dx,
                    y: f64::from(r.y) * fit.factor + fit.dy,
                    width: f64::from(r.w) * fit.factor,
                    height: f64::from(r.h) * fit.factor,
                    name: screen.name(),
                    resolution: resolution_label((width, height)),
                    mirror: false,
                }
            })
            .collect();
        // each mirror inside its source, four fifths as wide, a tenth in from the sides and the
        // bottom and under the source's own text at the top
        for index in 0..self.layout.len() {
            let Some(source) = self
                .mirrored(index)
                .filter(|_| self.layout[index].monitor.enabled)
            else {
                continue;
            };
            let Some(over) = drawn.iter().find(|d| d.monitor == source && !d.mirror).cloned() else {
                continue;
            };
            // the top edge never crosses the two lines of the source's text; a source too short for
            // that gives the text half of it at most
            let top = (over.y + over.height / 10.0).max(over.y + LABEL_HEIGHT.min(over.height / 2.0));
            let bottom = over.y + over.height * 0.9;
            drawn.push(Drawn {
                monitor: index,
                x: over.x + over.width / 10.0,
                y: top,
                width: over.width * 0.8,
                height: (bottom - top).max(1.0),
                name: self.layout[index].name(),
                resolution: gettext("espelho de {name}").replace("{name}", &over.name),
                mirror: true,
            });
        }
        drawn
    }

    /// The monitor under the drawing's point `x`, `y`: a mirror cannot be dragged.
    pub fn hit(&self, fit: &Fit, x: f64, y: f64) -> Option<usize> {
        self.drawn(fit)
            .into_iter()
            .filter(|d| !d.mirror)
            .find(|d| (d.x..d.x + d.width).contains(&x) && (d.y..d.y + d.height).contains(&y))
            .map(|d| d.monitor)
    }

    /// Where the monitor dropped at `x`, `y` goes: the nearest place where it touches another
    /// along an edge, overlaps none and leaves no monitor apart. `None` when there is none.
    pub fn snap(&self, monitor: usize, x: i32, y: i32) -> Option<(i32, i32)> {
        let others: Vec<Rect> = self
            .rects()
            .into_iter()
            .filter(|(index, _)| *index != monitor)
            .map(|(_, rect)| rect)
            .collect();
        if others.is_empty() {
            return Some((x, y));
        }
        let size = self.layout[monitor].size();
        nearest(&others, size, (x, y), |rect| {
            let mut all = others.clone();
            all.push(rect);
            valid(&all)
        })
        .map(|rect| (rect.x, rect.y))
    }

    /// Makes the change, writes the set's entry and, for anything but the scale, starts the
    /// countdown; a second change while it counts starts it again, and going back goes back
    /// to before both. A change the page does not allow writes nothing.
    pub fn change(&mut self, change: Change, now: Instant) -> Result<(), FileError> {
        if self.dimmed.is_some() {
            return Ok(());
        }
        let before = self.layout.clone();
        let confirm = match change {
            // a mirror has no place or scale of its own
            Change::Place { monitor, .. } | Change::Scale { monitor, .. }
                if self.mirrored(monitor).is_some() =>
            {
                return Ok(());
            }
            Change::Scale { monitor, scale } => {
                self.layout[monitor].monitor.scale = scale;
                false
            }
            _ if self.fixed() => return Ok(()),
            Change::Place { monitor, x, y } => {
                let Some((x, y)) = self.snap(monitor, x, y) else {
                    return Ok(());
                };
                (self.layout[monitor].monitor.x, self.layout[monitor].monitor.y) = (x, y);
                true
            }
            Change::Resolution {
                monitor,
                width,
                height,
            } => {
                let screen = &mut self.layout[monitor];
                let rates = screen.rates_at(width, height);
                let (_, _, refresh) = screen.mode();
                let refresh = match rates.contains(&refresh) {
                    true => refresh,
                    false => *rates.first().unwrap_or(&refresh),
                };
                screen.monitor.mode = Some(Mode {
                    width,
                    height,
                    refresh: Some(refresh),
                });
                true
            }
            Change::Refresh { monitor, mhz } => {
                let screen = &mut self.layout[monitor];
                let (width, height, _) = screen.mode();
                screen.monitor.mode = Some(Mode {
                    width,
                    height,
                    refresh: Some(mhz),
                });
                true
            }
            Change::Rotation { monitor, rotation } => {
                self.layout[monitor].monitor.rotation = rotation;
                true
            }
            Change::Enabled { monitor, on: false } => {
                if self.can_turn_off(monitor).is_err() {
                    return Ok(());
                }
                // off, it mirrors nothing and is mirrored by none
                let id = self.layout[monitor].monitor.id.clone();
                for screen in &mut self.layout {
                    if screen.monitor.mirror.as_ref() == Some(&id) {
                        screen.monitor.mirror = None;
                    }
                }
                self.layout[monitor].monitor.mirror = None;
                self.layout[monitor].monitor.enabled = false;
                true
            }
            Change::Mirror { monitor, of } => {
                let source = of.filter(|of| self.mirror_choices(monitor).contains(of));
                if of.is_some() && source.is_none() {
                    return Ok(());
                }
                self.layout[monitor].monitor.mirror = source.map(|of| self.layout[of].monitor.id.clone());
                true
            }
            Change::Enabled { monitor, on: true } => {
                // to the right of the rightmost, as Koema Comp puts a monitor it does not know
                if let Some(rightmost) = self.rects().iter().map(|(_, r)| r).max_by_key(|r| r.x + r.w) {
                    let screen = &mut self.layout[monitor].monitor;
                    (screen.x, screen.y) = (rightmost.x + rightmost.w, rightmost.y);
                }
                self.layout[monitor].monitor.enabled = true;
                true
            }
        };
        self.settle();
        if self.layout == before {
            return Ok(());
        }
        // shortcut: the change is in the file before it is confirmed, and only this Painel puts
        // it back; one that crashes, is killed or is logged out of within the time leaves it.
        // Upgrade when it bites: a marker in the user's state folder that Koema Comp, at its start
        // and when the Painel's client goes, and the next Painel honour.
        let previous = self.write()?;
        if confirm {
            self.pending = Some(Pending {
                previous: self.pending.take().map_or(previous, |pending| pending.previous),
                deadline: now + confirmation(),
            });
        }
        self.reload();
        Ok(())
    }

    /// Why what the window mode fixes is out of reach, said on each line of it: the page's
    /// notice says it once, for the whole page.
    pub fn fixed_why(&self) -> Option<String> {
        self.fixed().then(|| gettext("No modo janela só a escala vale."))
    }

    /// Why the resolution, refresh rate and scale lists of monitor `index` cannot be changed:
    /// the window mode fixes them, a monitor that is off has none, and a mirror has no scale
    /// or place.
    pub fn lists_why(&self, index: usize) -> Option<String> {
        if let Some(why) = self.fixed_why() {
            return Some(why);
        }
        if let Some(source) = self.mirrored(index) {
            return Some(
                gettext("Espelho de {name}: não tem escala nem lugar próprios.")
                    .replace("{name}", &self.layout[source].name()),
            );
        }
        (!self.layout[index].monitor.enabled)
            .then(|| gettext("Desligado. Ligue-o para escolher a resolução, a taxa e a escala."))
    }

    /// Whether the file has an entry for this set of monitors, which [`Monitors::reset`] takes
    /// out.
    pub fn written(&self) -> bool {
        let ids: Vec<MonitorId> = self.layout.iter().map(|s| s.monitor.id.clone()).collect();
        let loaded = koema_config::load(&self.dir, &KoemaComp::default());
        loaded.config.arrangement.iter().any(|set| set.is_of(&ids))
    }

    /// Takes the set's entry out of the file, for Koema Comp's automatic arrangement: kept only
    /// once confirmed, as any change.
    pub fn reset(&mut self, now: Instant) -> Result<(), FileError> {
        if self.dimmed.is_some() || !self.written() {
            return Ok(());
        }
        let previous = self.put_entry(None)?;
        self.pending = Some(Pending {
            previous: self.pending.take().map_or(previous, |pending| pending.previous),
            deadline: now + confirmation(),
        });
        self.reload();
        Ok(())
    }

    /// After a monitor changed size or went on or off: when they overlap or one is apart, each
    /// in turn from the top left is put against those before it, as near as it was.
    fn settle(&mut self) {
        let mut rects = self.rects();
        if valid(&rects.iter().map(|(_, r)| *r).collect::<Vec<_>>()) {
            return;
        }
        rects.sort_by_key(|(_, r)| (r.x, r.y));
        let mut placed: Vec<Rect> = Vec::new();
        for (index, rect) in rects {
            let rect = match placed.is_empty() {
                true => rect,
                false => nearest(&placed, (rect.w, rect.h), (rect.x, rect.y), |rect| {
                    !placed.iter().any(|p| overlaps(p, &rect))
                })
                .expect("the right of the rightmost is free"),
            };
            (self.layout[index].monitor.x, self.layout[index].monitor.y) = (rect.x, rect.y);
            placed.push(rect);
        }
    }

    /// Writes the set's entry, moved so that the leftmost and topmost monitors on are at 0;
    /// gives the entry it had before, `None` for none.
    fn write(&self) -> Result<Option<Table>, FileError> {
        let rects = self.rects();
        let left = rects.iter().map(|(_, r)| r.x).min().unwrap_or(0);
        let top = rects.iter().map(|(_, r)| r.y).min().unwrap_or(0);
        let entry = Arrangement {
            line: None,
            monitors: self
                .layout
                .iter()
                .map(|screen| Monitor {
                    x: screen.monitor.x - left,
                    y: screen.monitor.y - top,
                    ..screen.monitor.clone()
                })
                .collect(),
        };
        let key = KoemaComp::KEYS
            .iter()
            .find(|key| key.path == ARRANGEMENT)
            .expect("the arrangement is a key");
        let one = KoemaComp {
            arrangement: vec![entry],
            ..KoemaComp::default()
        };
        let table = (key.get)(&one)
            .as_array_of_tables()
            .and_then(|tables| tables.get(0).cloned());
        self.put_entry(table)
    }

    /// Puts `entry` as the set's entry in the file as it is now on disk, or takes the set's out
    /// with `None`; the other sets' entries stay as written. Gives the set's entry before.
    // shortcut: the comments inside the set's own entry, below its [[arrangement]], are lost
    // when it is written again; keep them if users write any there
    fn put_entry(&self, entry: Option<Table>) -> Result<Option<Table>, FileError> {
        let file = koema_config::file_in(&self.dir, KoemaComp::FILE);
        let document = koema_config::document(&file)?;
        let loaded = koema_config::load(&self.dir, &KoemaComp::default());
        let mut tables = document
            .get("arrangement")
            .and_then(Item::as_array_of_tables)
            .cloned()
            .unwrap_or_default();
        // the file changed by hand since it was read: no entry is put over one not read
        if tables.len() != loaded.config.arrangement.len() {
            return Err(FileError {
                file,
                line: None,
                reason: gettext("O arranjo no arquivo tem um erro e não é mudado até ser corrigido."),
            });
        }
        let ids: Vec<MonitorId> = self.layout.iter().map(|s| s.monitor.id.clone()).collect();
        let index = loaded.config.arrangement.iter().position(|set| set.is_of(&ids));
        let before = index.and_then(|i| tables.get(i).cloned());
        let mut kept = ArrayOfTables::new();
        for (i, table) in tables.iter_mut().enumerate() {
            if Some(i) != index {
                kept.push(table.clone());
            } else if let Some(mut entry) = entry.clone() {
                // the comment above its [[arrangement]] and its place in the file stay
                *entry.decor_mut() = table.decor().clone();
                entry.set_position(table.position());
                kept.push(entry);
            }
        }
        if index.is_none()
            && let Some(entry) = entry
        {
            kept.push(entry);
        }
        let item = (!kept.is_empty()).then_some(Item::ArrayOfTables(kept));
        koema_config::set(&file, ARRANGEMENT, item)?;
        Ok(before)
    }

    /// The whole seconds left to confirm the change, `None` with none waiting.
    pub fn seconds_left(&self, now: Instant) -> Option<u64> {
        self.pending.as_ref().map(|pending| {
            pending
                .deadline
                .saturating_duration_since(now)
                .as_secs_f64()
                .ceil() as u64
        })
    }

    /// Goes back when the time to confirm is over; whether it went back.
    pub fn tick(&mut self, now: Instant) -> Result<bool, FileError> {
        match &self.pending {
            Some(pending) if now >= pending.deadline => self.undo().map(|()| true),
            _ => Ok(false),
        }
    }

    /// Confirms the change waiting.
    pub fn keep(&mut self) {
        self.pending = None;
    }

    /// Writes back the set's entry from before the change waiting, if any, in the file as it is
    /// now: by the user, at the end of the time, or when the Painel closes.
    pub fn undo(&mut self) -> Result<(), FileError> {
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        self.put_entry(pending.previous)?;
        self.reload();
        Ok(())
    }
}

/// `"1920 × 1080"`.
pub fn resolution_label((width, height): (i32, i32)) -> String {
    format!("{width} × {height}")
}

/// `"59,94 Hz"`, from mHz.
pub fn refresh_label(mhz: i32) -> String {
    let hz = format!("{:.3}", f64::from(mhz) / 1000.0);
    let hz = hz.trim_end_matches('0').trim_end_matches('.');
    format!("{} Hz", hz.replace('.', ","))
}

/// The scales offered: automatic, then 1 to 3 by 0.25.
pub fn scales() -> Vec<Option<f64>> {
    std::iter::once(None)
        .chain((4..=12).map(|quarters| Some(f64::from(quarters) / 4.0)))
        .collect()
}

/// The rotations offered, in degrees clockwise.
pub const ROTATIONS: [u16; 4] = [0, 90, 180, 270];

/// `"Normal"` or `"90°"`.
pub fn rotation_label(rotation: u16) -> String {
    match rotation {
        0 => gettext("Normal"),
        degrees => format!("{degrees}°"),
    }
}

/// `"Automática"` or `"1,25×"`.
pub fn scale_label(scale: Option<f64>) -> String {
    match scale {
        None => gettext("Automática"),
        Some(scale) => format!("{}×", scale.to_string().replace('.', ",")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Whether they share a piece of edge; a corner is not enough.
fn touch(a: &Rect, b: &Rect) -> bool {
    let shared = |a0: i32, a1: i32, b0: i32, b1: i32| a0.max(b0) < a1.min(b1);
    ((a.x + a.w == b.x || b.x + b.w == a.x) && shared(a.y, a.y + a.h, b.y, b.y + b.h))
        || ((a.y + a.h == b.y || b.y + b.h == a.y) && shared(a.x, a.x + a.w, b.x, b.x + b.w))
}

/// No two overlap, and every one is reached from the first through edges they share.
fn valid(rects: &[Rect]) -> bool {
    for (i, a) in rects.iter().enumerate() {
        if rects[i + 1..].iter().any(|b| overlaps(a, b)) {
            return false;
        }
    }
    let mut reached = vec![false; rects.len()];
    let mut next = vec![0];
    while let Some(i) = next.pop() {
        if rects.is_empty() || std::mem::replace(&mut reached[i], true) {
            continue;
        }
        next.extend((0..rects.len()).filter(|&j| !reached[j] && touch(&rects[i], &rects[j])));
    }
    reached.iter().all(|&r| r)
}

/// The place nearest to `at` for a monitor of `size` against an edge of one of `others`, slid
/// along it to an edge of the same side when that is near, among those `ok` takes.
fn nearest(
    others: &[Rect],
    (w, h): (i32, i32),
    (x, y): (i32, i32),
    ok: impl Fn(Rect) -> bool,
) -> Option<Rect> {
    let align = |at: i32, side: i32, start: i32, end: i32| {
        if (at - start).abs() <= side / 20 {
            start
        } else if (at + side - end).abs() <= side / 20 {
            end - side
        } else {
            at
        }
    };
    let mut candidates = Vec::new();
    for o in others {
        let beside = align(y.clamp(o.y - h + 1, o.y + o.h - 1), h, o.y, o.y + o.h);
        let over = align(x.clamp(o.x - w + 1, o.x + o.w - 1), w, o.x, o.x + o.w);
        candidates.extend([
            (o.x + o.w, beside),
            (o.x - w, beside),
            (over, o.y + o.h),
            (over, o.y - h),
        ]);
    }
    candidates
        .into_iter()
        .map(|(x, y)| Rect { x, y, w, h })
        .filter(|rect| ok(*rect))
        .min_by_key(|rect| {
            let (dx, dy) = (i64::from(rect.x - x), i64::from(rect.y - y));
            dx * dx + dy * dy
        })
}
