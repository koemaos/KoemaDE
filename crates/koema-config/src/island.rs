//! `island.toml`: the Ilha's bars and the Widgets with a name of their own, what the Koema Shell
//! shows and the Painel de Configurações edits.

use std::{collections::BTreeMap, ops::RangeInclusive, path::Path};

use gettextrs::gettext;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike, value};

use crate::{FileError, Key, Model, Rejected, koema_comp::MonitorId};

#[derive(Debug, Clone, PartialEq)]
pub struct Island {
    /// `[[bar]]`, in the file's order; empty, `bar = []`: no Ilha.
    pub bars: Vec<Bar>,
    /// `[widget.<name>]`, by name.
    pub widgets: BTreeMap<String, Widget>,
}

impl Default for Island {
    fn default() -> Self {
        let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        Self {
            bars: vec![Bar {
                left: names(&["workspaces", "tiling"]),
                // the window's own title bar already shows its title: `window_title` is there to ask for
                center: names(&["media"]),
                right: names(&[
                    "weather",
                    "privacy",
                    "network",
                    "volume",
                    "battery",
                    "keyboard_layout",
                    "notifications",
                ]),
                ..Bar::new("main")
            }],
            widgets: BTreeMap::new(),
        }
    }
}

impl Island {
    /// The Widget a zone's `name` stands for: a type with its default options, or a
    /// `[widget.<name>]`.
    pub fn widget(&self, name: &str) -> Option<Widget> {
        Widget::of_type(name).or_else(|| self.widgets.get(name).cloned())
    }
}

/// One `[[bar]]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// What the Painel de Configurações finds it by: no two bars share it.
    pub name: String,
    pub position: Position,
    pub width: Width,
    /// `None`: every monitor.
    pub monitors: Option<Vec<MonitorId>>,
    /// The Zonas, each the names of its Widgets in order.
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}

impl Bar {
    /// A bar named `name` with every key the file leaves out.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            position: Position::Top,
            width: Width::Content,
            monitors: None,
            left: vec![],
            center: vec![],
            right: vec![],
        }
    }
}

/// The side of the monitor a bar is on. The file also knows `"left"` and `"right"`, the bar
/// standing up, which does not exist yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// As wide as its Widgets, in the middle.
    Content,
    /// The monitor's whole width.
    Full,
}

impl Width {
    /// Each width as the file writes it.
    pub const VALUES: [(Width, &'static str); 2] = [(Width::Content, "content"), (Width::Full, "full")];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(w, _)| *w == self)
            .expect("every width")
            .1
    }
}

/// A Widget: its type and that type's options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Widget {
    Workspaces,
    WindowTitle {
        /// The letters of the title shown before it is cut with an ellipsis.
        max_length: u32,
    },
    Media,
    Volume,
    KeyboardLayout,
    Clock,
    /// The Tiling layout of the Área de Trabalho the bar's monitor shows.
    TilingLayout,
    /// The windows of the active window's Pilha.
    Stack,
    /// The on and off buttons of the Tiling, each shown or not.
    TilingControl {
        tiling: bool,
        monocle: bool,
        floating: bool,
    },
    /// How many Notificações the Histórico holds.
    Notifications,
    /// The Não perturbe, shown and switched.
    DoNotDisturb,
    /// The button that opens the Ajustes rápidos.
    QuickSettings,
    /// The Bluetooth's state; a click opens the Ajustes rápidos.
    Bluetooth,
    /// The network's state, Wi-Fi or cable; a click opens the Ajustes rápidos.
    Network,
    /// The processor and the memory in use, in percent; a click opens a Painel with a graph.
    CpuMemory,
    /// The speed of the network in use, down and up; a click opens a Painel with a graph.
    NetworkSpeed,
    /// The timer, the stopwatch and the Pomodoro: what counts, and the Painel that sets them.
    Timer,
    /// The date and the next event; a click opens the Painel do calendário, the one the clock of
    /// the Barra de Tarefas opens.
    Calendar,
    /// The Tiling of the Área de Trabalho the bar's monitor shows, as one icon: on or off and
    /// the layout. A click opens its Painel do Widget (the switch and the layouts), the middle
    /// button turns the Tiling on or off.
    Tiling,
    /// The temperature of the city chosen in `weather.toml`, under the sky's icon; a click opens
    /// the Painel with the next 24 hours and the search for a city.
    Weather,
    /// Which apps use the microphone, the camera, and whether the screen is captured: gone from
    /// the bar while nothing is; a click opens a Painel do Widget that names them.
    Privacy,
    /// The battery's charge; a click opens a Painel with the time left and the power plan. It is
    /// not there on a machine without a battery.
    Battery,
    /// The brightness of the screen the system dims; the wheel changes it and a click opens a
    /// Painel with a slider and the luz noturna.
    Brightness,
}

impl Widget {
    /// Every type, with its default options.
    pub const TYPES: [Widget; 23] = [
        Widget::Workspaces,
        Widget::WindowTitle { max_length: 30 },
        Widget::Media,
        Widget::Volume,
        Widget::KeyboardLayout,
        Widget::Clock,
        Widget::TilingLayout,
        Widget::Stack,
        Widget::TilingControl {
            tiling: true,
            monocle: true,
            floating: true,
        },
        Widget::Notifications,
        Widget::DoNotDisturb,
        Widget::QuickSettings,
        Widget::Bluetooth,
        Widget::Network,
        Widget::CpuMemory,
        Widget::NetworkSpeed,
        Widget::Timer,
        Widget::Calendar,
        Widget::Tiling,
        Widget::Weather,
        Widget::Privacy,
        Widget::Battery,
        Widget::Brightness,
    ];

    /// What `max_length` of a `window_title` may be.
    pub const MAX_LENGTH: RangeInclusive<i64> = 1..=200;

    /// The type's name, as the file writes it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Widget::Workspaces => "workspaces",
            Widget::WindowTitle { .. } => "window_title",
            Widget::Media => "media",
            Widget::Volume => "volume",
            Widget::KeyboardLayout => "keyboard_layout",
            Widget::Clock => "clock",
            Widget::TilingLayout => "tiling_layout",
            Widget::Stack => "stack",
            Widget::TilingControl { .. } => "tiling_control",
            Widget::Notifications => "notifications",
            Widget::DoNotDisturb => "do_not_disturb",
            Widget::QuickSettings => "quick_settings",
            Widget::Bluetooth => "bluetooth",
            Widget::Network => "network",
            Widget::CpuMemory => "cpu_memory",
            Widget::NetworkSpeed => "network_speed",
            Widget::Timer => "timer",
            Widget::Calendar => "calendar",
            Widget::Tiling => "tiling",
            Widget::Weather => "weather",
            Widget::Privacy => "privacy",
            Widget::Battery => "battery",
            Widget::Brightness => "brightness",
        }
    }

    /// The type named `name`, with its default options.
    pub fn of_type(name: &str) -> Option<Widget> {
        Self::TYPES.into_iter().find(|widget| widget.type_name() == name)
    }

    /// Its options, as the file writes them.
    fn options(&self) -> Vec<(&'static str, Item)> {
        match self {
            Widget::WindowTitle { max_length } => vec![("max_length", value(i64::from(*max_length)))],
            Widget::TilingControl {
                tiling,
                monocle,
                floating,
            } => vec![
                ("tiling", value(*tiling)),
                ("monocle", value(*monocle)),
                ("floating", value(*floating)),
            ],
            _ => vec![],
        }
    }
}

/// The keys of a `[[bar]]`, in the order the file writes them.
const BAR_KEYS: [&str; 7] = ["name", "position", "width", "monitors", "left", "center", "right"];

/// `bar` as its `[[bar]]` writes it, every key written.
fn bar_table(bar: &Bar) -> Table {
    let names = |names: &[String]| value(names.iter().collect::<toml_edit::Array>());
    let mut table = Table::new();
    table["name"] = value(&bar.name);
    table["position"] = value("top");
    table["width"] = value(bar.width.name());
    if let Some(monitors) = &bar.monitors {
        let mut array = toml_edit::Array::new();
        for id in monitors {
            let mut monitor = toml_edit::InlineTable::new();
            match id {
                MonitorId::Edid { make, model, serial } => {
                    monitor.insert("make", make.into());
                    monitor.insert("model", model.into());
                    monitor.insert("serial", serial.into());
                }
                MonitorId::Connector(connector) => drop(monitor.insert("connector", connector.into())),
            }
            array.push(monitor);
        }
        table["monitors"] = value(array);
    }
    table["left"] = names(&bar.left);
    table["center"] = names(&bar.center);
    table["right"] = names(&bar.right);
    table
}

/// `widget` as its `[widget.<name>]` writes it.
fn widget_table(widget: &Widget) -> Table {
    let mut table = Table::new();
    table["type"] = value(widget.type_name());
    for (name, item) in widget.options() {
        table[name] = item;
    }
    table
}

impl Model for Island {
    const FILE: &'static str = "island.toml";
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: BAR,
            description: "As barras da Ilha, um [[bar]] para cada: name, obrigatório e único; position, só \"top\" por \
                          enquanto; width, \"content\" (a largura dos Widgets) ou \"full\" (a do monitor); monitors, \
                          como [{ connector = \"DP-1\" }] ou [{ make = \"…\", model = \"…\", serial = \"…\" }], todos \
                          sem a chave; e as Zonas left, center e right, cada uma a lista dos Widgets dela. Um Widget \
                          é um tipo (workspaces, window_title, media, volume, keyboard_layout, clock, tiling_layout, stack, \
                          tiling_control, notifications, do_not_disturb, quick_settings, bluetooth, network, cpu_memory, \
                          network_speed, timer, calendar, tiling, weather, privacy, battery, brightness) ou o nome de um \
                          [widget.<nome>]. bar = [] tira a Ilha.",
            get: |c| Item::ArrayOfTables(c.bars.iter().map(bar_table).collect()),
            // the entries are read by `check`, each with its own line
            set: |_, item| {
                crate::koema_comp::tables(item)
                    .map(drop)
                    .ok_or_else(|| gettext("precisa ser uma lista de [[bar]]"))
            },
        },
        Key {
            path: WIDGET,
            description: "Os Widgets com nome próprio, um [widget.<nome>] para cada, com type, o tipo, e as opções \
                          dele: window_title (que não vem de fábrica) tem max_length, quantas letras do título \
                          aparecem e a largura que o Widget sempre ocupa (de 1 a 200; 30 sem a chave; a largura para em 60 letras, e o título inteiro se lê na dica); tiling_control tem tiling, monocle e floating, true ou false, que mostram ou \
                          escondem cada botão (true sem a chave). Uma Zona cita o Widget pelo nome, que não pode ser o de um tipo.",
            get: |c| match c.widgets.is_empty() {
                true => Item::None,
                false => {
                    let mut table = Table::new();
                    table.set_implicit(true);
                    for (name, widget) in &c.widgets {
                        table.insert(name, Item::Table(widget_table(widget)));
                    }
                    Item::Table(table)
                }
            },
            // the Widgets are read by `check`, each with its own line
            set: |_, item| {
                item.as_table_like()
                    .map(drop)
                    .ok_or_else(|| gettext("precisa ser tabelas [widget.<nome>]"))
            },
        },
    ];

    /// Reads `[[bar]]` and `[widget.<name>]`: an entry that is not valid is an error on its line,
    /// and the bars and the Widgets as a whole keep the ones in force.
    fn check(
        config: &mut Self,
        in_force: &Self,
        document: &Table,
        line: &dyn Fn(usize) -> usize,
        warnings: &mut Vec<(Option<usize>, String)>,
    ) -> Vec<Rejected> {
        let shaped = document
            .get("bar")
            .is_none_or(|item| crate::koema_comp::tables(item).is_some())
            && document.get("widget").is_none_or(Item::is_table_like);
        // a wrong shape is the key's error, given already
        match shaped.then(|| read(document, line, warnings)) {
            Some(Ok(island)) => {
                *config = island;
                vec![]
            }
            Some(Err(errors)) => {
                *config = in_force.clone();
                errors
            }
            None => {
                *config = in_force.clone();
                vec![]
            }
        }
    }
}

const BAR: &[&str] = &["bar"];
const WIDGET: &[&str] = &["widget"];

/// The Ilha `document` describes, or its errors.
fn read(
    document: &Table,
    line: &dyn Fn(usize) -> usize,
    warnings: &mut Vec<(Option<usize>, String)>,
) -> Result<Island, Vec<Rejected>> {
    let mut errors = Vec::new();
    let mut widgets = BTreeMap::new();
    match document.get("widget").map(Item::as_table_like) {
        None => {}
        Some(None) => errors.push((WIDGET, None, gettext("precisa ser tabelas [widget.<nome>]"))),
        Some(Some(table)) => {
            for (name, item) in table.iter() {
                match read_widget(name, item, line, warnings) {
                    Ok(widget) => drop(widgets.insert(name.to_owned(), widget)),
                    Err((inner, reason)) => {
                        errors.push((WIDGET, inner.or(key_line(table, name, line)), reason))
                    }
                }
            }
        }
    }
    let mut island = Island {
        bars: vec![],
        widgets,
    };
    match document.get("bar").map(crate::koema_comp::tables) {
        None => island.bars = Island::default().bars,
        Some(None) => errors.push((BAR, None, gettext("precisa ser uma lista de [[bar]]"))),
        Some(Some(tables)) => {
            for table in tables {
                let at = table.span().map(|span| line(span.start));
                match read_bar(table, &island, line, warnings) {
                    Ok(bar) if island.bars.iter().any(|other| other.name == bar.name) => errors.push((
                        BAR,
                        at,
                        gettext("já há uma barra com o nome {name}").replace("{name}", &bar.name),
                    )),
                    Ok(bar) => island.bars.push(bar),
                    Err((inner, reason)) => errors.push((BAR, inner.or(at), reason)),
                }
            }
        }
    }
    match errors.is_empty() {
        true => Ok(island),
        false => Err(errors),
    }
}

/// An error and its line; `None` when it is the entry's own.
type Wrong = (Option<usize>, String);

fn key_line(table: &dyn TableLike, name: &str, line: &dyn Fn(usize) -> usize) -> Option<usize> {
    table
        .key(name)
        .and_then(|key| key.span())
        .map(|span| line(span.start))
}

fn unknown_key(table: &dyn TableLike, name: &str, line: &dyn Fn(usize) -> usize) -> Wrong {
    (
        key_line(table, name, line),
        format!("{} {name}", gettext("chave desconhecida, ignorada:")),
    )
}

/// One `[widget.<name>]`.
fn read_widget(
    name: &str,
    item: &Item,
    line: &dyn Fn(usize) -> usize,
    warnings: &mut Vec<(Option<usize>, String)>,
) -> Result<Widget, Wrong> {
    if Widget::of_type(name).is_some() {
        return Err((
            None,
            gettext("{name} é o nome de um tipo de Widget; um Widget com nome próprio precisa de outro")
                .replace("{name}", name),
        ));
    }
    let table = item.as_table_like().ok_or_else(|| {
        (
            None,
            format!("{name}: {}", gettext("precisa ser uma tabela [widget.<nome>]")),
        )
    })?;
    let kind = table.get("type").ok_or_else(|| {
        (
            None,
            format!("{name}: {}", gettext("falta o type, o tipo do Widget")),
        )
    })?;
    let mut widget = kind.as_str().and_then(Widget::of_type).ok_or_else(|| {
        let types: Vec<&str> = Widget::TYPES.iter().map(Widget::type_name).collect();
        let (last, first) = types.split_last().expect("there are types");
        (
            key_line(table, "type", line),
            format!(
                "type: {} {}; {} {} {} {last}",
                gettext("tipo de Widget desconhecido:"),
                kind.as_str()
                    .map_or_else(|| kind.to_string().trim().to_owned(), str::to_owned),
                gettext("os tipos são"),
                first.join(", "),
                gettext("e"),
            ),
        )
    })?;
    for (key, item) in table.iter().filter(|(key, _)| *key != "type") {
        match (&mut widget, key) {
            (Widget::WindowTitle { max_length }, "max_length") => {
                *max_length = crate::integer(item, Widget::MAX_LENGTH)
                    .map_err(|reason| (key_line(table, key, line), format!("{key}: {reason}")))?
                    as u32;
            }
            (
                Widget::TilingControl {
                    tiling,
                    monocle,
                    floating,
                },
                "tiling" | "monocle" | "floating",
            ) => {
                let button = match key {
                    "tiling" => tiling,
                    "monocle" => monocle,
                    _ => floating,
                };
                *button = item.as_bool().ok_or_else(|| {
                    let reason = gettext("precisa ser true ou false");
                    (key_line(table, key, line), format!("{key}: {reason}"))
                })?;
            }
            _ => warnings.push(unknown_key(table, key, line)),
        }
    }
    Ok(widget)
}

/// One `[[bar]]`, whose Zonas may cite `island`'s Widgets.
fn read_bar(
    table: &Table,
    island: &Island,
    line: &dyn Fn(usize) -> usize,
    warnings: &mut Vec<(Option<usize>, String)>,
) -> Result<Bar, Wrong> {
    for (key, _) in table.iter().filter(|(key, _)| !BAR_KEYS.contains(key)) {
        warnings.push(unknown_key(table, key, line));
    }
    let wrong = |key: &str, reason: String| (key_line(table, key, line), format!("{key}: {reason}"));
    let name = table
        .get("name")
        .ok_or_else(|| (None, gettext("uma barra precisa de name, o nome dela")))?
        .as_str()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| wrong("name", gettext("precisa ser um texto")))?;
    let mut bar = Bar::new(name);
    match table.get("position").map(Item::as_str) {
        None | Some(Some("top")) => {}
        Some(Some("left" | "right")) => {
            return Err((
                None,
                format!(
                    "position: {}",
                    gettext(
                        "a barra em pé, na esquerda ou na direita, ainda não existe; por enquanto só \"top\""
                    )
                ),
            ));
        }
        Some(_) => return Err(wrong("position", gettext("precisa ser \"top\""))),
    }
    if let Some(item) = table.get("width") {
        bar.width = Width::VALUES
            .iter()
            .find(|(_, name)| item.as_str() == Some(name))
            .ok_or_else(|| wrong("width", gettext("precisa ser \"content\" ou \"full\"")))?
            .0;
    }
    if let Some(item) = table.get("monitors") {
        let monitors: Option<Vec<MonitorId>> =
            item.as_array()
                .filter(|array| !array.is_empty())
                .and_then(|array| {
                    array
                        .iter()
                        .map(|monitor| {
                            let monitor = monitor.as_inline_table()?;
                            let known = ["make", "model", "serial", "connector"];
                            if monitor.iter().any(|(key, _)| !known.contains(&key)) {
                                return None;
                            }
                            crate::koema_comp::monitor_id(monitor).ok()
                        })
                        .collect()
                });
        bar.monitors = Some(monitors.ok_or_else(|| {
            wrong(
                "monitors",
                gettext(
                    "precisa ser uma lista de monitores, como [{ connector = \"DP-1\" }] ou \
                     [{ make = \"…\", model = \"…\", serial = \"…\" }]",
                ),
            )
        })?);
    }
    for (key, zone) in [
        ("left", &mut bar.left),
        ("center", &mut bar.center),
        ("right", &mut bar.right),
    ] {
        let Some(item) = table.get(key) else { continue };
        let not_names = || wrong(key, gettext("precisa ser uma lista de nomes de Widgets"));
        for name in item.as_array().ok_or_else(not_names)? {
            let text = name.as_str().ok_or_else(not_names)?;
            if island.widget(text).is_none() {
                let at = name.span().map(|span| line(span.start));
                return Err((at, format!("{key}: {} {text}", gettext("Widget desconhecido:"))));
            }
            zone.push(text.to_owned());
        }
    }
    Ok(bar)
}

/// Writes `bars` as the list of bars of the `island.toml` `file`, `bar = []` for none. A bar the
/// file has is found by its name and changed in place, key by key, so that its comments stay; the
/// others are added at the end, and the file's bars not in `bars` taken out. Refused, the file
/// unchanged, when it is not TOML, when its Ilha has an error, or when `bars` would give one.
/// "Voltar ao padrão" is `set(file, &["bar"], None)`.
// shortcut: bars already in the file keep the file's order, not `bars`'; follow `bars` once the
// Painel reorders bars
pub fn set_bars(file: &Path, bars: &[Bar]) -> Result<(), FileError> {
    set_bars_forgetting(file, bars, &[])
}

/// [`set_bars`], taking out in the same write each Widget of `names` the Painel made ([`MADE`])
/// that none of `bars` cites; a Widget written by hand, or with another comment above, stays.
pub fn set_bars_forgetting(file: &Path, bars: &[Bar], names: &[String]) -> Result<(), FileError> {
    let (document, island) = current(file)?;
    let tables: Vec<&Table> = document
        .get("bar")
        .and_then(Item::as_array_of_tables)
        .map(|tables| tables.iter().collect())
        .unwrap_or_default();
    let mut list = ArrayOfTables::new();
    for bar in bars {
        // the file's tables are its bars, in order, when it has an Ilha without error
        let (mut table, was) = match tables
            .iter()
            .zip(&island.bars)
            .find(|(_, was)| was.name == bar.name)
        {
            Some((table, was)) => ((*table).clone(), was.clone()),
            None => {
                let mut table = Table::new();
                table["name"] = value(&bar.name);
                (table, Bar::new(&bar.name))
            }
        };
        edit(
            &mut table,
            &bar_table(&was),
            &bar_table(bar),
            &bar_table(&Bar::new(&bar.name)),
        );
        list.push(table);
    }
    // the comment above the file's first bar, often the file's header, stays when it goes
    let header = (tables.first().zip(island.bars.first()))
        .filter(|(_, first)| !bars.iter().any(|bar| bar.name == first.name))
        .and_then(|(table, _)| Some((table.decor().prefix()?.as_str()?.to_owned(), table.position())))
        .filter(|(prefix, _)| prefix.contains('#'));
    let empty = list.is_empty();
    let mut document = document;
    // before the header finds the table after the first bar, which may be one of these
    let cited = |name: &String| {
        bars.iter().any(|bar| {
            [&bar.left, &bar.center, &bar.right]
                .iter()
                .any(|z| z.contains(name))
        })
    };
    if let Some(widgets) = document.get_mut("widget").and_then(Item::as_table_like_mut) {
        for name in names.iter().filter(|name| !cited(name)) {
            let made = (widgets.get(name).and_then(Item::as_table))
                .and_then(|table| table.decor().prefix()?.as_str().map(|p| p.trim() == MADE));
            if made == Some(true) {
                widgets.remove(name);
            }
        }
    }
    crate::replace(
        document.as_table_mut(),
        "bar",
        Some(match empty {
            true => value(toml_edit::Array::new()),
            false => Item::ArrayOfTables(list),
        }),
    );
    if let Some((prefix, position)) = header {
        keep_above(&mut document, &prefix, position, empty);
    }
    written(file, document)
}

/// Gives the bar named `from` of the `island.toml` `file` the name `to`, in place, so that its
/// comments stay. Refused, the file unchanged, as [`set_bars`] is, and when no bar is `from`.
pub fn rename_bar(file: &Path, from: &str, to: &str) -> Result<(), FileError> {
    let (mut document, island) = current(file)?;
    let Some(at) = island.bars.iter().position(|bar| bar.name == from) else {
        return Err(FileError {
            file: file.to_owned(),
            line: None,
            reason: gettext("não há barra com o nome {name}").replace("{name}", from),
        });
    };
    match (document.get_mut("bar"))
        .and_then(Item::as_array_of_tables_mut)
        .and_then(|tables| tables.get_mut(at))
    {
        Some(table) => {
            crate::replace(table, "name", Some(value(to)));
            written(file, document)
        }
        // the default Ilha, which the file does not have: written whole
        None => {
            let mut bars = island.bars;
            bars[at].name = to.into();
            set_bars(file, &bars)
        }
    }
}

/// Puts `prefix`, the comment above a table taken out at `position`, above the table that came
/// next in `document`, or above `bar = []` when the list is `empty`.
fn keep_above(document: &mut DocumentMut, prefix: &str, position: Option<isize>, empty: bool) {
    fn each(table: &mut Table, f: &mut dyn FnMut(&mut Table)) {
        for (_, item) in table.iter_mut() {
            let tables: Vec<&mut Table> = match item {
                Item::Table(table) => vec![table],
                Item::ArrayOfTables(tables) => tables.iter_mut().collect(),
                _ => vec![],
            };
            for table in tables {
                f(table);
                each(table, f);
            }
        }
    }
    let printed = |table: &Table| (!table.is_implicit() && !table.is_dotted()).then(|| table.position());
    let mut next = None;
    each(document.as_table_mut(), &mut |table| {
        if let Some(Some(at)) = printed(table)
            && Some(at) > position
            && next.is_none_or(|next| at < next)
        {
            next = Some(at);
        }
    });
    // the table found by its place, or else the first new bar, which has none
    let wanted = |at: Option<isize>| match next {
        Some(next) => at == Some(next),
        None => at.is_none(),
    };
    let mut given = false;
    each(document.as_table_mut(), &mut |table| {
        if !given && printed(table).is_some_and(wanted) {
            let own = table
                .decor()
                .prefix()
                .and_then(|own| own.as_str())
                .unwrap_or_default();
            let joined = format!("{prefix}{own}");
            table.decor_mut().set_prefix(joined);
            given = true;
        }
    });
    if !given
        && empty
        && let Some(mut key) = document.key_mut("bar")
    {
        key.leaf_decor_mut().set_prefix(prefix);
    }
}

/// The comment above a `[widget.<name>]` the Painel de Configurações made, alone above it: what
/// tells it from one written by hand, which the Painel never takes out. Never translated, so
/// that it is found in any language.
pub const MADE: &str = "# Feito pelo Painel de Configurações: sai do arquivo quando nenhuma zona \
                        o cita. Apague esta linha para guardá-lo.";

/// Writes `widget` as `[widget.<name>]` of the `island.toml` `file`, changing only the keys
/// that differ, or takes it out with `None`. Refused, the file unchanged, as [`set_bars`] is: a
/// Widget a Zona cites is not taken out.
pub fn set_widget(file: &Path, name: &str, widget: Option<&Widget>) -> Result<(), FileError> {
    widget_written(file, name, widget, false)
}

/// [`set_widget`] for a Widget the Painel makes: a new `[widget.<name>]` has [`MADE`] above it,
/// for [`set_bars_forgetting`] to take it out once no Zona cites it.
pub fn make_widget(file: &Path, name: &str, widget: &Widget) -> Result<(), FileError> {
    widget_written(file, name, Some(widget), true)
}

fn widget_written(file: &Path, name: &str, widget: Option<&Widget>, made: bool) -> Result<(), FileError> {
    let (document, island) = current(file)?;
    let parent = document.get("widget").and_then(Item::as_table_like);
    let Some(widget) = widget else {
        return match parent.is_some_and(|parent| parent.contains_key(name)) {
            true => put(file, document, &["widget", name], None),
            false => Ok(()),
        };
    };
    let (mut table, was) = match (
        parent.and_then(|parent| parent.get(name)),
        island.widgets.get(name),
    ) {
        (Some(Item::Table(table)), Some(was)) => (table.clone(), widget_table(was)),
        _ => {
            let mut table = Table::new();
            if made {
                let above = if document.as_table().is_empty() { "" } else { "\n" };
                table.decor_mut().set_prefix(format!("{above}{MADE}\n"));
            }
            (table, Table::new())
        }
    };
    let mut blank = widget_table(&Widget::of_type(widget.type_name()).expect("every Widget is of a type"));
    blank.remove("type");
    edit(&mut table, &was, &widget_table(widget), &blank);
    match parent {
        Some(_) => put(file, document, &["widget", name], Some(Item::Table(table))),
        None => {
            // no empty [widget] above it
            let mut parent = Table::new();
            parent.set_implicit(true);
            parent.insert(name, Item::Table(table));
            put(file, document, WIDGET, Some(Item::Table(parent)))
        }
    }
}

/// The `island.toml` `file` as it is on disk now, and its Ilha; an error when it is not TOML or
/// its Ilha has an error, which is never written over.
fn current(file: &Path) -> Result<(DocumentMut, Island), FileError> {
    let document = crate::document(file)?;
    let island = read(document.as_table(), &|_| 0, &mut vec![]).map_err(|_| FileError {
        file: file.to_owned(),
        line: None,
        reason: gettext("A Ilha no arquivo tem um erro e não é mudada até ser corrigida."),
    })?;
    Ok((document, island))
}

/// Changes in `table` each key whose value goes from `was` to `will`, both as the model writes
/// them; a key whose new value is the one in `blank`, what leaving it out means, is taken out.
fn edit(table: &mut Table, was: &Table, will: &Table, blank: &Table) {
    let text = |table: &Table, key: &str| table.get(key).map(Item::to_string);
    let mut keys: Vec<&str> = was.iter().map(|(key, _)| key).collect();
    keys.extend(
        will.iter()
            .map(|(key, _)| key)
            .filter(|key| !was.contains_key(key)),
    );
    for key in keys {
        if text(was, key) != text(will, key) {
            let new = will.get(key).filter(|_| text(will, key) != text(blank, key));
            crate::replace(table, key, new.cloned());
        }
    }
}

/// [`crate::set`]s `item` at `path` of `file`, `document` as it is on disk now, unless the Ilha it
/// gives has an error.
fn put(file: &Path, mut document: DocumentMut, path: &[&str], item: Option<Item>) -> Result<(), FileError> {
    let (name, tables) = path.split_last().expect("a key has a name");
    let mut table: &mut dyn TableLike = document.as_table_mut();
    for name in tables {
        table = table
            .get_mut(name)
            .and_then(Item::as_table_like_mut)
            .expect("the caller found the table");
    }
    crate::replace(table, name, item);
    written(file, document)
}

/// Writes `document` as the `island.toml` `file`, unless the Ilha it gives has an error.
fn written(file: &Path, document: DocumentMut) -> Result<(), FileError> {
    if let Err(errors) = read(document.as_table(), &|_| 0, &mut vec![]) {
        let (key, _, reason) = &errors[0];
        return Err(FileError {
            file: file.to_owned(),
            line: None,
            reason: format!("{}: {reason}", key.last().expect("a key has a name")),
        });
    }
    // a linked file stays linked, as `set` keeps it
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    crate::write(&file, &document.to_string())
}
