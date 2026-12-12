//! The Ilha page: the bars of `island.toml`, each with its name, its width, its monitors and its
//! three Zonas of Widgets, and the options of a Widget, under the preview of the Ilha. One option,
//! the bars' key, whose control ([`Control::Island`]) is the whole editor: the view draws
//! [`Bars`] and gives it each [`Change`], written in place by `koema_config::island`, never the
//! whole list over the file's comments.
//!
//! A Widget of a Zona is found by its bar, the index in [`Island::bars`], and its [`Spot`]. Every
//! reordering is the one [`Change::Move`], to the place the Widget ends at: the buttons ask
//! [`Bars::up`] and [`Bars::down`] for it, and a drop gives its own.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use koema_config::{
    FileError,
    appearance::Appearance,
    island::{self, Bar, Island, Widget, Width},
    koemawm::MonitorId,
    shell::{Clock, Shell},
};
use koema_shell::theme::{self, Tema};
use serde::Deserialize;
use serde_json::Value;

use crate::{Control, File, Page, list_in_error, monitors::Output};

pub const ID: &str = "island";
const BAR: &[&str] = &["bar"];

pub fn page(dir: &Path) -> Page {
    let file = File::<Island>::read(dir);
    let mut setting = file.setting(
        BAR,
        "view-grid-symbolic",
        gettext("Barras da Ilha"),
        gettext(
            "Que Widgets aparecem em que zona e em que ordem, a largura e os monitores de \
             uma barra, e quantas letras do título aparecem.",
        ),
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
        group: gettext("Koema Shell"),
        icon: "view-grid-symbolic",
        name: gettext("Ilha"),
        settings: vec![setting],
        preview: None,
        tiling: None,
    }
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

/// The half of a row a drop lands on: before the row's Widget, or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Upper,
    Lower,
}

/// A Widget of a Zona, as its row shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// As the Zona cites it: a type or a Widget of its own.
    pub name: String,
    pub label: String,
    /// The letters of the title, for a title of the active window.
    pub max_length: Option<u32>,
}

/// The monitors a bar can be on, and which it is.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorChoices {
    /// The bar is on every monitor, the file without its `monitors`.
    pub all: bool,
    /// koemaWM's monitors, then those the bar names that are not plugged in.
    pub each: Vec<MonitorChoice>,
    /// Why the monitors cannot be chosen now.
    pub dimmed: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonitorChoice {
    /// As the file writes it: koemaWM's, as it came.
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
    /// The letters of the title at `at`: a type gets a Widget of its own for it.
    MaxLength {
        bar: usize,
        at: Spot,
        max_length: u32,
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

/// koemaWM's `outputs` answer, the monitors it has; `None` without one, outside koemaWM.
pub fn outputs(answer: Option<Value>) -> Option<Vec<Output>> {
    Vec::<Output>::deserialize(answer?).ok()
}

/// What a monitor the bar names is called when koemaWM does not say.
fn id_label(id: &MonitorId) -> String {
    match id {
        MonitorId::Edid { make, model, .. } => format!("{make} {model}"),
        MonitorId::Connector(connector) => connector.clone(),
    }
}

fn type_label(widget: &Widget) -> String {
    match widget {
        Widget::Workspaces => gettext("Áreas de Trabalho"),
        Widget::WindowTitle { .. } => gettext("Título da janela ativa"),
        Widget::Media => gettext("Mídia"),
        Widget::Volume => gettext("Volume"),
        Widget::KeyboardLayout => gettext("Layout do teclado"),
        Widget::Clock => gettext("Relógio"),
        Widget::TilingLayout => gettext("Layout do Tiling"),
        Widget::Stack => gettext("Pilha da janela ativa"),
        Widget::TilingControl { .. } => gettext("Controle do Tiling"),
        Widget::Notifications => gettext("Contagem de notificações"),
        Widget::DoNotDisturb => gettext("Não perturbe"),
        Widget::QuickSettings => gettext("Ajustes rápidos"),
        Widget::Bluetooth => gettext("Bluetooth"),
        Widget::Network => gettext("Rede"),
    }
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
        let scheme = koema_config::load(dir, &Appearance::default())
            .config
            .color_scheme;
        Self {
            file: dir.join(<Island as koema_config::Model>::FILE),
            island: island.clone(),
            tema: theme::read(dir, theme::chosen(&shell.theme, scheme)).ok(),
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
            .map(|name| Row {
                name: name.clone(),
                label: self.label(name),
                max_length: match self.island.widget(name) {
                    Some(Widget::WindowTitle { max_length }) => Some(max_length),
                    _ => None,
                },
            })
            .collect()
    }

    /// What a Zona can be given: every type, then the file's Widgets of their own; a name and
    /// its label each.
    pub fn addable(&self) -> Vec<(String, String)> {
        (Widget::TYPES.iter().map(|widget| widget.type_name().to_owned()))
            .chain(self.island.widgets.keys().cloned())
            .map(|name| {
                let label = self.label(&name);
                (name, label)
            })
            .collect()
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
    /// row at that index or on no row (the Zona's end); `None` where it already is.
    pub fn dropped(&self, bar: usize, from: Spot, zone: Zone, on: Option<(usize, Half)>) -> Option<Change> {
        let len = self::zone(&self.island.bars[bar], zone).len();
        let index = match on {
            None => len,
            Some((row, Half::Upper)) => row,
            Some((row, Half::Lower)) => row + 1,
        }
        .min(len);
        // the rows below its own move up once it leaves
        let position = match zone == from.zone && index > from.position {
            true => index - 1,
            false => index,
        };
        let to = Spot { zone, position };
        (to != from).then_some(Change::Move { bar, from, to })
    }

    /// The monitors the bar `bar` can be given, with koemaWM's `outputs` (`None` outside it).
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
                    "Fora do koemaWM o Painel de Configurações não sabe quais monitores há: \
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

    /// Whether `name` is a title of its own named as the page names the ones it makes: only those
    /// may go once uncited, and the library still asks for the Painel's comment above them.
    fn made(&self, name: &str) -> bool {
        let numbered = name
            .strip_prefix("window_title_")
            .is_some_and(|n| n.parse::<u32>().is_ok());
        numbered && matches!(self.island.widgets.get(name), Some(Widget::WindowTitle { .. }))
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
            Change::MaxLength { bar, at, max_length } => {
                let Some(name) = zone(&bars[bar], at.zone).get(at.position).cloned() else {
                    return Ok(());
                };
                let widget = Widget::WindowTitle { max_length };
                if Widget::of_type(&name).is_none() {
                    return island::set_widget(file, &name, Some(&widget));
                }
                if Widget::of_type(&name) == Some(widget.clone()) {
                    return Ok(());
                }
                // a Widget of its own, named before the Zona cites it
                let own = (1..)
                    .map(|n| format!("window_title_{n}"))
                    .find(|name| !self.island.widgets.contains_key(name))
                    .expect("a free name");
                island::make_widget(file, &own, &widget)?;
                zone_mut(&mut bars[bar], at.zone)[at.position] = own;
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
