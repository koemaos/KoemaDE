//! The Ilha page: the preview of the Ilha, the Galeria de Widgets (one switch for each type of
//! Widget, the options of the ones that have any behind a gear), and, lower, the bars of
//! `island.toml` with their names, widths and monitors. One option, the bars' key, whose control
//! ([`Control::Island`]) is the whole editor: the view draws [`Bars`] and gives it each
//! [`Change`], written in place by `koema_config::island`, never the whole list over the file's
//! comments.
//!
//! A Widget of a Zona is found by its bar, the index in [`Island::bars`], and its [`Spot`]. Every
//! reordering is the one [`Change::Move`], to the place the Widget ends at: the keys ask
//! [`Bars::up`] and [`Bars::down`] for it, and a drop in the preview gives its own. A switch of
//! the Galeria is one [`Change::Toggle`]: on puts the type at the end of its usual Zona, off takes
//! every citation of it out of the bar.

pub mod gallery;

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use koema_config::{
    FileError,
    island::{self, Bar, Island, Widget, Width},
    koema_comp::MonitorId,
    shell::{Clock, Shell},
};
use koema_shell::theme::{self, Tema};
use serde::Deserialize;
use serde_json::Value;

use crate::{Control, File, Page, list_in_error, monitors::Output};

pub const ID: &str = koema_shell::island::PAGE;
const BAR: &[&str] = &["bar"];

pub fn page(dir: &Path) -> Page {
    let file = File::<Island>::read(dir);
    let mut setting = file.setting(
        BAR,
        "view-grid-symbolic",
        gettext("Barras da Ilha"),
        gettext("Mais de uma barra, a largura de cada uma e em que monitores ela aparece."),
        Control::Island(Box::new(Bars::read(dir, &file.loaded.config))),
    );
    // an error in a bar or in a Widget of its own: the page shows the Ilha in force, and the
    // library refuses to write over the file's
    let reasons: Vec<&str> = (file.loaded.rejected.iter())
        .map(|(_, reason)| reason.as_str())
        .collect();
    if setting.dimmed.is_none() && !reasons.is_empty() {
        setting.dimmed = Some(list_in_error(&file.path, &reasons.join("\n")));
    }
    Page {
        id: ID,
        group: gettext("Personalização"),
        icon: "view-grid-symbolic",
        name: gettext("Ilha"),
        about: gettext("Escolha os Widgets da Ilha e arraste-os na prévia para mudar a ordem."),
        settings: vec![setting],
        preview: None,
        tiling: None,
    }
    .in_sections(vec![(0, gettext("Barras, largura e monitores"))])
}

/// A Zona of a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Left,
    Center,
    Right,
}

impl Zone {
    /// In the bar's order, which is the order a Widget moves across them.
    pub const ALL: [Zone; 3] = [Zone::Left, Zone::Center, Zone::Right];

    pub fn name(self) -> String {
        match self {
            Zone::Left => gettext("Esquerda"),
            Zone::Center => gettext("Centro"),
            Zone::Right => gettext("Direita"),
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|zone| *zone == self).expect("a Zona")
    }
}

/// Where a Widget is in its bar: its Zona and its place in it, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub zone: Zone,
    pub position: usize,
}

/// The half of a Widget a drop lands on: the first half, which puts the dropped one before it, or
/// the second, which puts it after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Before,
    After,
}

/// A Widget of a Zona, as its row shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// As the Zona cites it: a type or a Widget of its own.
    pub name: String,
    pub label: String,
    /// The letters of the title, for a title of the active window.
    pub max_length: Option<u32>,
    /// The Widget the name stands for, with its options.
    pub widget: Widget,
}

/// A row of the Galeria for one bar: what the Galeria says of the type, and what the bar does
/// with it.
/// Where a bar cites a type: the Zone and place, the name it has there, and the Widget as it is.
pub type Places = Vec<(Spot, String, Widget)>;

#[derive(Debug, Clone, PartialEq)]
pub struct GalleryRow {
    pub entry: gallery::Entry,
    /// Where the bar cites the type, by its name or by a Widget of the file's own: the Widget as
    /// it is there, with its options.
    pub places: Places,
}

impl GalleryRow {
    /// The switch is on: the bar cites the type at least once.
    pub fn on(&self) -> bool {
        !self.places.is_empty()
    }

    /// The type has options of its own, which a gear shows.
    pub fn has_options(&self) -> bool {
        Widget::of_type(self.entry.type_name).is_some_and(|widget| has_options(&widget))
    }
}

/// Whether the type of `widget` has options of its own to set.
pub fn has_options(widget: &Widget) -> bool {
    matches!(widget, Widget::WindowTitle { .. } | Widget::TilingControl { .. })
}

/// The monitors a bar can be on, and which it is.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorChoices {
    /// The bar is on every monitor, the file without its `monitors`.
    pub all: bool,
    /// Koema Comp's monitors, then those the bar names that are not plugged in.
    pub each: Vec<MonitorChoice>,
    /// Why the monitors cannot be chosen now.
    pub dimmed: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonitorChoice {
    /// As the file writes it: Koema Comp's, as it came.
    pub id: MonitorId,
    pub label: String,
    pub chosen: bool,
}

/// A bar of the preview: its width and the Widgets of each Zona, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewBar {
    pub width: Width,
    pub zones: [Vec<Widget>; 3],
}

/// A change the user makes on the page, to the bar at that index of [`Island::bars`].
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// The Widget at `from` to `to`, the place it ends at, in its Zona or another.
    Move {
        bar: usize,
        from: Spot,
        to: Spot,
    },
    /// A Widget named `name`, a type or one of the file's own, at the end of `zone`.
    Add {
        bar: usize,
        zone: Zone,
        name: String,
    },
    Remove {
        bar: usize,
        at: Spot,
    },
    /// The Widget at `at` with these options: a type with its default options gets a Widget of
    /// its own for them.
    Options {
        bar: usize,
        at: Spot,
        widget: Widget,
    },
    /// Every Widget of the type `type_name` in the bar on or off: on puts it at the end of its
    /// usual Zona, off takes out each place of the bar that cites it, a Widget of its own too.
    Toggle {
        bar: usize,
        type_name: String,
        on: bool,
    },
    Width {
        bar: usize,
        width: Width,
    },
    /// A monitor taken in or left out; none left is every monitor.
    Monitor {
        bar: usize,
        monitor: MonitorId,
        on: bool,
    },
    AllMonitors {
        bar: usize,
    },
    AddBar {
        name: String,
    },
    RemoveBar {
        bar: usize,
    },
    Rename {
        bar: usize,
        name: String,
    },
}

/// The page's control: the Ilha the files make, to change.
#[derive(Debug, Clone, PartialEq)]
pub struct Bars {
    file: PathBuf,
    /// The Ilha in force: the default one without the bars' key.
    pub island: Island,
    /// The Tema the shell puts in force, for the preview; `None` when it has an error.
    pub tema: Option<Tema>,
    /// `shell.toml`'s clock, the Ilha's too.
    pub clock: Clock,
}

/// Koema Comp's `outputs` answer, the monitors it has; `None` without one, outside Koema Comp.
pub fn outputs(answer: Option<Value>) -> Option<Vec<Output>> {
    Vec::<Output>::deserialize(answer?).ok()
}

/// What a monitor the bar names is called when Koema Comp does not say.
fn id_label(id: &MonitorId) -> String {
    match id {
        MonitorId::Edid { make, model, .. } => format!("{make} {model}"),
        MonitorId::Connector(connector) => connector.clone(),
    }
}

/// The name of a type of Widget: the Galeria's, or the type's own name for one it has no entry for.
fn type_label(widget: &Widget) -> String {
    gallery::of(widget.type_name()).map_or_else(|| widget.type_name().to_owned(), |entry| entry.name)
}

fn zone(bar: &Bar, zone: Zone) -> &Vec<String> {
    match zone {
        Zone::Left => &bar.left,
        Zone::Center => &bar.center,
        Zone::Right => &bar.right,
    }
}

fn zone_mut(bar: &mut Bar, zone: Zone) -> &mut Vec<String> {
    match zone {
        Zone::Left => &mut bar.left,
        Zone::Center => &mut bar.center,
        Zone::Right => &mut bar.right,
    }
}

impl Bars {
    /// The page for `dir`, whose Ilha in force is `island`.
    pub fn read(dir: &Path, island: &Island) -> Self {
        let shell = koema_config::load(dir, &Shell::default()).config;
        Self {
            file: dir.join(<Island as koema_config::Model>::FILE),
            island: island.clone(),
            tema: theme::read(dir, theme::chosen(&shell.theme)).ok(),
            clock: shell.clock,
        }
    }

    /// The label of the Widget named `name`: its type's, and its own name for one of the file's.
    pub fn label(&self, name: &str) -> String {
        match (Widget::of_type(name), self.island.widget(name)) {
            (Some(widget), _) => type_label(&widget),
            (None, Some(widget)) => format!("{} ({name})", type_label(&widget)),
            (None, None) => name.to_owned(),
        }
    }

    /// The rows of `zone` of the bar `bar`.
    pub fn rows(&self, bar: usize, zone: Zone) -> Vec<Row> {
        self::zone(&self.island.bars[bar], zone)
            .iter()
            .filter_map(|name| {
                let widget = self.island.widget(name)?;
                Some(Row {
                    name: name.clone(),
                    label: self.label(name),
                    max_length: match &widget {
                        Widget::WindowTitle { max_length } => Some(*max_length),
                        _ => None,
                    },
                    widget,
                })
            })
            .collect()
    }

    /// The Galeria for the bar `bar`: a row for each type of Widget, in the Galeria's order.
    pub fn gallery(&self, bar: usize) -> Vec<GalleryRow> {
        let bar = &self.island.bars[bar];
        gallery::rows()
            .into_iter()
            .map(|entry| {
                let mut places = Vec::new();
                for zone in Zone::ALL {
                    for (position, name) in self::zone(bar, zone).iter().enumerate() {
                        match self.island.widget(name) {
                            Some(widget) if widget.type_name() == entry.type_name => {
                                places.push((Spot { zone, position }, name.clone(), widget));
                            }
                            _ => {}
                        }
                    }
                }
                GalleryRow { entry, places }
            })
            .collect()
    }

    /// Where the Widget at `at` of the bar `bar` is, for a person who cannot see the preview:
    /// its name, its Zona and its place among those of the Zona.
    pub fn where_is(&self, bar: usize, at: Spot) -> String {
        let rows = self.rows(bar, at.zone);
        let label = rows
            .get(at.position)
            .map(|row| row.label.clone())
            .unwrap_or_default();
        // TRANSLATORS: where a Widget is in its Zona, as "Mídia: Centro, posição 2 de 3"
        gettext("{name}: {zone}, posição {position} de {total}")
            .replace("{name}", &label)
            .replace("{zone}", &at.zone.name())
            .replace("{position}", &(at.position + 1).to_string())
            .replace("{total}", &rows.len().to_string())
    }

    /// Where "up" takes the Widget at `at`: the place before, or the end of the Zona before;
    /// `None`, dimmed, for the first of the first Zona.
    pub fn up(&self, bar: usize, at: Spot) -> Option<Spot> {
        if at.position > 0 {
            return Some(Spot {
                position: at.position - 1,
                ..at
            });
        }
        let before = *Zone::ALL.get(at.zone.index().checked_sub(1)?)?;
        Some(Spot {
            zone: before,
            position: zone(&self.island.bars[bar], before).len(),
        })
    }

    /// Where "down" takes the Widget at `at`: the place after, or the start of the Zona after;
    /// `None`, dimmed, for the last of the last Zona.
    pub fn down(&self, bar: usize, at: Spot) -> Option<Spot> {
        if at.position + 1 < zone(&self.island.bars[bar], at.zone).len() {
            return Some(Spot {
                position: at.position + 1,
                ..at
            });
        }
        let after = *Zone::ALL.get(at.zone.index() + 1)?;
        Some(Spot {
            zone: after,
            position: 0,
        })
    }

    /// The move a drop of the Widget at `from` gives on `zone` of the same bar, on a half of the
    /// Widget at that index or on none (the Zona's end); `None` where it already is.
    pub fn dropped(&self, bar: usize, from: Spot, zone: Zone, on: Option<(usize, Half)>) -> Option<Change> {
        let len = self::zone(&self.island.bars[bar], zone).len();
        let index = match on {
            None => len,
            Some((row, Half::Before)) => row,
            Some((row, Half::After)) => row + 1,
        }
        .min(len);
        // the Widgets after its own move up once it leaves
        let position = match zone == from.zone && index > from.position {
            true => index - 1,
            false => index,
        };
        let to = Spot { zone, position };
        (to != from).then_some(Change::Move { bar, from, to })
    }

    /// The monitors the bar `bar` can be given, with Koema Comp's `outputs` (`None` outside it).
    pub fn monitors(&self, bar: usize, outputs: Option<&[Output]>) -> MonitorChoices {
        let named = self.island.bars[bar].monitors.as_deref().unwrap_or_default();
        let plugged: Vec<MonitorChoice> = (outputs.unwrap_or_default().iter())
            .map(|output| {
                let given = |field: &str| !field.is_empty() && field != "Unknown";
                MonitorChoice {
                    id: output.id.clone(),
                    label: match given(&output.make) && given(&output.model) {
                        true => format!("{} {}", output.make, output.model),
                        false => output.connector.clone(),
                    },
                    chosen: named.contains(&output.id),
                }
            })
            .collect();
        let away = (named.iter())
            .filter(|id| !plugged.iter().any(|choice| choice.id == **id))
            .map(|id| MonitorChoice {
                id: id.clone(),
                label: match outputs {
                    Some(_) => format!("{} {}", id_label(id), gettext("(não ligado)")),
                    None => id_label(id),
                },
                chosen: true,
            });
        MonitorChoices {
            all: named.is_empty(),
            each: plugged.iter().cloned().chain(away).collect(),
            dimmed: outputs.is_none().then(|| {
                gettext(
                    "Fora do Koema Comp o Painel de Configurações não sabe quais monitores há: \
                     os monitores de uma barra se escolhem dentro dele.",
                )
            }),
        }
    }

    /// The Ilha as the preview draws it: the bars in order, each Widget with its options.
    pub fn preview(&self) -> Vec<PreviewBar> {
        let widgets = |names: &[String]| -> Vec<Widget> {
            (names.iter())
                .filter_map(|name| self.island.widget(name))
                .collect()
        };
        (self.island.bars.iter())
            .map(|bar| PreviewBar {
                width: bar.width,
                zones: [widgets(&bar.left), widgets(&bar.center), widgets(&bar.right)],
            })
            .collect()
    }

    /// Why a bar cannot be named `name`, or `None` when it can.
    pub fn why_not_named(&self, name: &str) -> Option<String> {
        match name.trim() {
            "" => Some(gettext("Dê um nome à barra.")),
            name if self.island.bars.iter().any(|bar| bar.name == name) => {
                Some(gettext("Já há uma barra com esse nome."))
            }
            _ => None,
        }
    }

    /// Whether `name` is a Widget of its own named as the page names the ones it makes, the
    /// type's name and a number: only those may go once uncited, and the library still asks for
    /// the Painel's comment above them.
    fn made(&self, name: &str) -> bool {
        let Some((kind, number)) = name.rsplit_once('_') else {
            return false;
        };
        number.parse::<u32>().is_ok()
            && self
                .island
                .widgets
                .get(name)
                .is_some_and(|widget| widget.type_name() == kind)
    }

    /// Writes `change` to `island.toml`, keeping its comments and order.
    pub fn change(&self, change: Change) -> Result<(), FileError> {
        let mut bars = self.island.bars.clone();
        let file = &self.file;
        // the Widgets the change stops citing, to take out if the Painel made them
        let mut uncited: Vec<String> = Vec::new();
        match change {
            Change::Move { bar, from, to } => {
                let Some(name) = zone(&bars[bar], from.zone).get(from.position).cloned() else {
                    return Ok(());
                };
                zone_mut(&mut bars[bar], from.zone).remove(from.position);
                let list = zone_mut(&mut bars[bar], to.zone);
                list.insert(to.position.min(list.len()), name);
            }
            Change::Add { bar, zone, name } => zone_mut(&mut bars[bar], zone).push(name),
            Change::Remove { bar, at } => {
                let list = zone_mut(&mut bars[bar], at.zone);
                if at.position < list.len() {
                    uncited.push(list.remove(at.position));
                }
            }
            Change::Options { bar, at, widget } => {
                let Some(name) = zone(&bars[bar], at.zone).get(at.position).cloned() else {
                    return Ok(());
                };
                if Widget::of_type(&name).is_none() {
                    return island::set_widget(file, &name, Some(&widget));
                }
                if Widget::of_type(&name) == Some(widget.clone()) {
                    return Ok(());
                }
                // a Widget of its own, named before the Zona cites it
                let own = (1..)
                    .map(|n| format!("{}_{n}", widget.type_name()))
                    .find(|name| !self.island.widgets.contains_key(name))
                    .expect("a free name");
                island::make_widget(file, &own, &widget)?;
                zone_mut(&mut bars[bar], at.zone)[at.position] = own;
            }
            Change::Toggle { bar, type_name, on } => {
                let cites = |name: &String| {
                    self.island
                        .widget(name)
                        .is_some_and(|widget| widget.type_name() == type_name)
                };
                let already = Zone::ALL
                    .iter()
                    .any(|zone| self::zone(&bars[bar], *zone).iter().any(cites));
                match (on, already) {
                    (true, false) => {
                        let zone = gallery::of(&type_name).map_or(Zone::Right, |entry| entry.zone);
                        zone_mut(&mut bars[bar], zone).push(type_name.clone());
                    }
                    (false, true) => {
                        for zone in Zone::ALL {
                            let list = zone_mut(&mut bars[bar], zone);
                            uncited.extend(list.iter().filter(|name| cites(name)).cloned());
                            list.retain(|name| !cites(name));
                        }
                    }
                    // already as asked: nothing to write
                    _ => return Ok(()),
                }
            }
            Change::Width { bar, width } => bars[bar].width = width,
            Change::Monitor { bar, monitor, on } => {
                let mut named = bars[bar].monitors.take().unwrap_or_default();
                named.retain(|id| *id != monitor);
                if on {
                    named.push(monitor);
                }
                // `monitors = []` is no bar anywhere: none chosen is every monitor
                bars[bar].monitors = (!named.is_empty()).then_some(named);
            }
            Change::AllMonitors { bar } => bars[bar].monitors = None,
            // the default Ilha's Widgets, from the library's, so the two never differ
            Change::AddBar { name } => bars.push(Bar {
                name: name.trim().into(),
                ..Island::default().bars.swap_remove(0)
            }),
            Change::RemoveBar { bar } => {
                let gone = bars.remove(bar);
                uncited.extend([gone.left, gone.center, gone.right].concat());
            }
            Change::Rename { bar, name } => {
                return island::rename_bar(file, &bars[bar].name, name.trim());
            }
        }
        uncited.retain(|name| self.made(name));
        island::set_bars_forgetting(file, &bars, &uncited)
    }
}
