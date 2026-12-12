//! The Painel de Configurações' models, without GTK on screen: what the interface in `main.rs`
//! shows comes from here. They need no display, no graphical session and no D-Bus, so the tests
//! in `tests/` reach them directly. Its ways to the rest of KoemaOS are three: the files in the
//! configuration directory, through `koema_config`; koemaWM's query channel ([`query`]), whose
//! answers a model takes as arguments ([`monitors`], [`shortcuts`]; a page of options that
//! depends on them takes [`query::Running`], `None` outside koemaWM, and dims what they rule out
//! with its reason); and the shortcut recorder's request for the keys of koemaWM's shortcuts,
//! made by the view.
//!
//! Each page is two pieces:
//! - a model here, one module per page, a function from the configuration directory to a
//!   [`Page`]: its options, each a [`Setting`] made from a key of a `koema_config` model by
//!   [`File::setting`] (name, one-line description, icon, [`Control`], the value in the file and
//!   the default), and which are [`Dimmed`], why and where that leads. A page is mostly data:
//!   [`appearance`] is the pattern to copy;
//! - the view, `src/view.rs`, one for every page: a card per option, by its control kind. A
//!   change goes to [`change`]; the files are read again after it and after a change by hand.
//!
//! A new page is a module here, a line in [`pages`], and its tests: in "Dados dos widgets",
//! `tests/widget_data/<page>.rs`, what it shows for a file; in "Configuração e Temas",
//! `tests/config_and_themes.rs`, what it writes. [`search`] covers every page by itself.
//!
//! Beyond a card of one control, three kinds of thing, each as data the one view draws (see
//! [`themes`] and [`taskbar`]); a page needing something else adds a kind of its own the same way:
//! - a [`Control`] richer than one value, still one key: [`Control::Themes`], a list of choices
//!   with a sample or an error each; [`Control::Apps`], an ordered list to reorder and shorten;
//!   [`Control::Xkb`], an ordered list added to from the system's XKB registry by a search.
//!   The view rebuilds its rows when the files are read again, so the list follows them;
//! - a [`Preview`] on top of the page, [`Page::preview`]: what the files make the Koema Shell
//!   draw, from the shell's own library;
//! - a [`Setting`] made by hand for a file that is no `koema_config` [`Model`] (`pinned.toml`),
//!   with [`key_state`] for what [`File::setting`] gives every other.
//!
//! [`shortcuts`] adds two more: [`Setting::section`], a title over the card and those after it,
//! for a long page in groups; and a control that writes several keys at once
//! ([`Control::Keys`], the shortcut recorder, which may take a combination from another
//! action), through its own functions in [`shortcuts`] rather than [`change`]. [`island`] has
//! one option whose control is a whole editor with its own preview ([`Control::Island`]),
//! written by [`island::Bars::change`] too; only its reset goes through [`change`].
//!
//! A page that is no list of options, [`monitors`], has no cards: a model of its own with its
//! state (a change waiting for confirmation), and a view of its own (`src/monitors_view.rs`)
//! that the one view puts on the page with that id. So is [`network`], the first page of the
//! Sistema group, whose state is a service's (NetworkManager) and not a file's; [`bluetooth`] is the
//! second, BlueZ's, and [`som`] the third, the sound server's; [`energia`] has a file's options
//! (`[idle]`) and a service's cards (UPower, power-profiles-daemon) on one page; [`usuarios`] is
//! AccountsService's and `passwd`'s; [`atualizacoes`] is PackageKit's; [`datahora`] is `timedated`'s. [`impressoras`] is CUPS'.
//!
//! The Koema Shell's library (`koema_shell`) is a dependency: its Temas, pinned apps and clock
//! are the bar's. It never links gtk4-layer-shell into the Painel: only the shell's binary uses
//! it, and the linker leaves out a library nothing calls (`readelf -d` of `koema-painel` lists
//! no `libgtk4-layer-shell`).

pub mod acessibilidade;
pub mod animations;
pub mod aplicativos;
pub mod appearance;
pub mod atualizacoes;
pub mod bluetooth;
pub mod datahora;
pub mod effects;
pub mod energia;
pub mod escolher_tela;
pub mod idioma;
pub mod impressoras;
pub mod island;
pub mod keyboard;
pub mod luz_noturna;
pub mod monitors;
pub mod mouse;
pub mod network;
pub mod query;
pub mod shortcuts;
pub mod sobre;
pub mod som;
pub mod taskbar;
pub mod themes;
pub mod tiling;
pub mod usuarios;
pub mod windows;
pub mod xkb;

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use gtk4::{gio, prelude::*};
use koema_config::{
    FileError, Loaded, Model,
    appearance::{Accessibility, Appearance, ColorScheme},
    fold,
    koemawm::Tiling,
    shell::{Clock, Shell},
    shortcuts::{Action, Modifier},
    toml_edit::{DocumentMut, Item},
};
use koema_shell::{
    pinned,
    theme::{self, Tema},
};

/// The application id: the app file's name, the window's app id and its single-instance name.
/// Never `org.koema.Configuracoes`, an unrelated older program's.
pub const APP_ID: &str = "org.koema.PainelDeConfiguracoes";

/// A page of the sidebar.
#[derive(Debug, Clone)]
pub struct Page {
    /// Stable, in English: where a [`Lead`] goes.
    pub id: &'static str,
    /// The sidebar's title over its pages.
    pub group: String,
    /// A freedesktop icon name.
    pub icon: &'static str,
    pub name: String,
    pub settings: Vec<Setting>,
    /// The Barra de Tarefas drawn on top of the page, when the page changes it.
    pub preview: Option<Preview>,
    /// The `[tiling]` in force, for the windows drawn on top of the page with its room and its
    /// borders.
    pub tiling: Option<Tiling>,
}

/// The Barra de Tarefas as the files make the Koema Shell draw it, without the Desfoque.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    /// The Tema the shell puts in force, or why it does not take it (and keeps the one before).
    pub tema: Result<Tema, String>,
    /// The pinned apps, in the bar's order.
    pub apps: Vec<App>,
    pub clock: Clock,
    /// Whether the bar shows the alternador de Áreas de Trabalho.
    pub workspace_switcher: bool,
    pub alignment: koema_config::shell::Alignment,
    pub size: koema_config::shell::Size,
}

/// An installed app, or one that is not with its id for its name.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// The app file's id, e.g. `org.gnome.Nautilus.desktop`.
    pub id: String,
    pub name: String,
    /// The icon, as `gio::Icon::to_string` gives it.
    pub icon: Option<String>,
}

/// A Tema of the list of [`Control::Themes`].
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeChoice {
    /// What `theme` becomes: `None` takes the key out, Automático.
    pub value: Option<String>,
    pub name: String,
    /// The Tema as the bar would draw it, or why the bar would not take it.
    pub tema: Result<Tema, String>,
}

/// An option of a page, a card: one key of a configuration file.
#[derive(Debug, Clone)]
pub struct Setting {
    /// The file in the configuration directory.
    pub file: &'static str,
    /// The key in it, its tables then its name; with the page, the option's id.
    pub path: &'static [&'static str],
    pub icon: &'static str,
    pub name: String,
    pub description: String,
    pub control: Control,
    /// The key's value, as the file writes it (its default when the file leaves it out).
    pub value: Item,
    pub default: Item,
    /// The file has the key, even at its default: resetting takes it out.
    pub written: bool,
    /// Shown but not changeable.
    pub dimmed: Option<Dimmed>,
    /// Why the file's value is not the one in force, which the card shows instead.
    pub error: Option<String>,
    /// The title of the group this card starts, on a page in groups.
    pub section: Option<String>,
}

/// How an option is changed; each value in the file goes as that file writes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// A boolean.
    Switch,
    /// One of a few strings, side by side: each value and its label.
    Segmented(Vec<(&'static str, String)>),
    /// One of a list of strings: each value and its label.
    Choice(Vec<(&'static str, String)>),
    /// One of a list that changes with the files, such as the layouts of `layouts/`: each value
    /// and its label.
    Names(Vec<(String, String)>),
    /// One of a list of whole numbers of seconds, each with its label, to choose from a list
    /// that holds the value in the file too, even when it is none of the usual ones.
    Seconds(Vec<(i64, String)>),
    /// A number from `min` to `max`, by `step`: an integer when the three are.
    Slider { min: f64, max: f64, step: f64 },
    /// An image file's path, `""` for none.
    Image,
    /// A colour as `"#rrggbb"`.
    Color,
    /// The Tema, from the list of them; and the folder of the user's own, to open.
    Themes {
        choices: Vec<ThemeChoice>,
        folder: PathBuf,
    },
    /// The apps of an array of app file ids, in its order, to move up or down or take out.
    Apps(Vec<App>),
    /// A list of XKB layouts or options, in its order, to add to from the system's registry by a
    /// search, move up or down and take out.
    Xkb(xkb::XkbList),
    /// An action's combination of keys, set with the shortcut recorder: `shown` as the run mode
    /// reads it ("Nenhum" for none), `mode` the one it is recorded for, and whether it may be
    /// left without one.
    Keys {
        action: Action,
        shown: String,
        mode: Modifier,
        removable: bool,
    },
    /// One of the installed apps, by its app file id; the first, `""`, is the default.
    Program(Vec<App>),
    /// The user's shortcuts that run a command: each one's combination as the run mode reads it
    /// and its command, made and edited with the recorder for `mode`.
    Commands {
        rows: Vec<(String, String)>,
        mode: Modifier,
    },
    /// A button that puts every action back to its default combination; `changed`: some are
    /// not. Their clashes are checked for `mode`.
    ResetShortcuts { changed: bool, mode: Modifier },
    /// The rules of `[[tiling.rules]]`, as the file has them, to change with [`tiling::change`].
    Rules(Vec<tiling::RuleRow>),
    /// The Ilha's bars, to change with [`island::Bars::change`], and the preview on top.
    Island(Box<island::Bars>),
}

/// Why an option cannot be changed now.
#[derive(Debug, Clone, PartialEq)]
pub struct Dimmed {
    /// What it depends on, in a sentence.
    pub why: String,
    pub leads_to: Option<Lead>,
}

/// Where the user goes to undo what dims an option.
#[derive(Debug, Clone, PartialEq)]
pub enum Lead {
    /// Another option, on its page.
    Setting {
        page: &'static str,
        path: &'static [&'static str],
    },
    /// A file to open, the one in error.
    File(PathBuf),
}

/// A configuration file as a page reads it: the model `C`, and the file as written.
pub struct File<C> {
    /// Read with the defaults in force: a file in error shows them.
    pub loaded: Loaded<C>,
    pub path: PathBuf,
    /// The file as [`koema_config::set`] would change it; a file that is not TOML (or cannot be
    /// read) is never written, and every option of it is dimmed with the error.
    pub document: Result<DocumentMut, FileError>,
}

impl<C: Model> File<C> {
    pub fn read(dir: &Path) -> Self {
        Self::read_over(dir, &C::default())
    }

    /// Read with `in_force` as the model in force: what is not a key of the file, such as the
    /// run mode of the shortcuts.
    pub fn read_over(dir: &Path, in_force: &C) -> Self {
        let path = dir.join(C::FILE);
        Self {
            loaded: koema_config::load(dir, in_force),
            document: koema_config::document(&path),
            path,
        }
    }

    /// The option of the key at `path` of `C`.
    pub fn setting(
        &self,
        path: &'static [&'static str],
        icon: &'static str,
        name: String,
        description: String,
        control: Control,
    ) -> Setting {
        let key = C::KEYS
            .iter()
            .find(|key| key.path == path)
            .expect("a key of the model");
        let (written, dimmed) = key_state(&self.document, &self.path, path);
        let reasons: Vec<&str> = (self.loaded.rejected.iter())
            .filter(|(key, _)| *key == path)
            .map(|(_, reason)| reason.as_str())
            .collect();
        let error = (!reasons.is_empty()).then(|| reasons.join("\n"));
        let list = matches!(
            control,
            Control::Apps(_) | Control::Xkb(_) | Control::Commands { .. }
        );
        Setting {
            file: C::FILE,
            path,
            icon,
            name,
            description,
            control,
            value: (key.get)(&self.loaded.config),
            default: (key.get)(&C::default()),
            written,
            dimmed: dimmed.or_else(|| {
                // the page shows the list in force, not the file's: writing it would lose those
                // the user wrote
                list.then(|| error.as_ref().map(|error| list_in_error(&self.path, error)))
                    .flatten()
            }),
            error,
            section: None,
        }
    }
}

/// A list the file has in error, for `why`: never written whole, the user's would be lost.
pub fn list_in_error(file: &Path, why: &str) -> Dimmed {
    Dimmed {
        why: format!(
            "{} {why}",
            gettext("A lista no arquivo tem um erro e não é mudada aqui até ser corrigida:")
        ),
        leads_to: Some(Lead::File(file.to_owned())),
    }
}

/// Whether the key at `path` is in `document`, the file at `file`, and why it is dimmed: a file
/// that is not TOML is never written.
pub fn key_state(
    document: &Result<DocumentMut, FileError>,
    file: &Path,
    path: &[&str],
) -> (bool, Option<Dimmed>) {
    let written = document.as_ref().is_ok_and(|document| {
        path.iter()
            .try_fold(document.as_item(), |item, name| item.get(name))
            .is_some()
    });
    let dimmed = document.as_ref().err().map(|error| Dimmed {
        why: format!(
            "{} {error}",
            gettext("O arquivo tem um erro e não é mudado até ser corrigido:")
        ),
        leads_to: Some(Lead::File(file.to_owned())),
    });
    (written, dimmed)
}

/// The Tema `chosen` read as the shell reads it, or its errors in a sentence.
fn tema(dir: &Path, chosen: &str) -> Result<Tema, String> {
    theme::read(dir, chosen).map_err(|errors| {
        errors
            .iter()
            .map(|error| match error.line {
                Some(line) => format!("{} {line}: {}", gettext("linha"), error.reason),
                None => error.reason.clone(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// The pinned apps' ids as the bar pins them, the file's or the defaults, and whether the file
/// lists them.
fn pinned_ids(dir: &Path, installed: &[gio::AppInfo]) -> Vec<String> {
    // a file with an error: the defaults, as the page shows any file in error
    pinned::read(dir)
        .ok()
        .flatten()
        .unwrap_or_else(|| pinned::default(installed))
}

/// The apps of `ids`, by the `installed` ones.
fn apps(ids: &[String], installed: &[gio::AppInfo]) -> Vec<App> {
    ids.iter()
        .map(|id| {
            let info = installed.iter().find(|info| info.id().as_deref() == Some(id));
            App {
                id: id.clone(),
                name: info.map_or_else(|| id.clone(), |info| info.display_name().into()),
                icon: info
                    .and_then(|info| info.icon())
                    .and_then(|icon| IconExt::to_string(&icon))
                    .map(String::from),
            }
        })
        .collect()
}

/// The bar as the files in `dir` make it.
fn preview(dir: &Path, installed: &[gio::AppInfo]) -> Preview {
    let shell = koema_config::load(dir, &Shell::default()).config;
    let scheme = koema_config::load(dir, &Appearance::default())
        .config
        .color_scheme;
    Preview {
        tema: tema(dir, theme::chosen(&shell.theme, scheme)),
        apps: apps(&pinned_ids(dir, installed), installed),
        clock: shell.clock,
        workspace_switcher: shell.workspace_switcher,
        alignment: shell.taskbar_alignment,
        size: shell.taskbar_size,
    }
}

/// Every page, in the sidebar's order.
pub fn pages(dir: &Path) -> Vec<Page> {
    pages_with(dir, query::running())
}

/// [`pages`], with what koemaWM answered, asked once for every page: the window waits for it.
pub fn pages_with(dir: &Path, running: Option<query::Running>) -> Vec<Page> {
    // asked once: the window waits for the list of apps
    let installed = gtk4::gio::AppInfo::all();
    vec![
        taskbar::page_among(dir, &installed),
        themes::page_among(dir, &installed),
        island::page(dir),
        windows::page(dir),
        tiling::page(dir),
        effects::page(dir, running.as_ref()),
        animations::page(dir, running.as_ref()),
        appearance::page(dir),
        acessibilidade::page(dir),
        monitors::page(),
        luz_noturna::page(dir),
        keyboard::page(dir, running.as_ref(), xkb::registry()),
        mouse::page(dir, running.as_ref()),
        shortcuts::page_among(dir, running.as_ref(), &installed),
        network::page(),
        bluetooth::page(),
        impressoras::page(),
        som::page(),
        energia::page(dir),
        usuarios::page(),
        datahora::page(),
        idioma::page(),
        atualizacoes::page(),
        aplicativos::page(),
        sobre::page(),
    ]
}

/// The stop of a [`Control::Slider`] from `min` by `step` nearest `value`, with two digits at most,
/// as it is written.
pub fn slider_stop(min: f64, step: f64, value: f64) -> f64 {
    let stop = min + ((value - min) / step).round() * step;
    (stop * 100.0).round() / 100.0
}

/// The options whose name or description has every word of `text`, whatever the case and the
/// accents, as (page, option) indices in the pages' order. Nothing for nothing typed.
pub fn search(pages: &[Page], text: &str) -> Vec<(usize, usize)> {
    let words: Vec<String> = text.split_whitespace().map(fold).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (p, page) in pages.iter().enumerate() {
        for (s, setting) in page.settings.iter().enumerate() {
            let text = fold(&format!("{} {}", setting.name, setting.description));
            if words.iter().all(|word| text.contains(word.as_str())) {
                found.push((p, s));
            }
        }
    }
    found
}

/// The pages whose name has every word of `text`, as [`search`] finds options: Monitores has no
/// option of its own to find.
pub fn pages_named(pages: &[Page], text: &str) -> Vec<usize> {
    let words: Vec<String> = text.split_whitespace().map(fold).collect();
    (0..pages.len())
        .filter(|&p| {
            !words.is_empty()
                && words
                    .iter()
                    .all(|word| fold(&pages[p].name).contains(word.as_str()))
        })
        .collect()
}

impl Setting {
    /// Whether its reset can be used: its key is in the file, and it is not dimmed by an error
    /// there (story 8). A dimmed option otherwise still goes back to its default.
    pub fn resettable(&self) -> bool {
        // its own file in error, not another one it depends on (the XKB registry)
        let in_error = (self.dimmed.as_ref()).is_some_and(|dimmed| {
            matches!(&dimmed.leads_to, Some(Lead::File(file)) if file.file_name() == Some(self.file.as_ref()))
        });
        self.written && !in_error
    }
}

/// Writes `value` as the option's key in `dir`, or takes the key out with `None`, back to its
/// default: the file keeps its comments, order and other keys, and one with an error is
/// refused, as is an option dimmed.
pub fn change(dir: &Path, setting: &Setting, value: Option<Item>) -> Result<(), FileError> {
    let file = dir.join(setting.file);
    // a file in error gives its own error, with its line
    koema_config::document(&file)?;
    // a dimmed option only goes back to its default, and not while its file is in error
    if let Some(dimmed) = &setting.dimmed
        && (value.is_some() || !setting.resettable())
    {
        return Err(FileError {
            file,
            line: None,
            reason: dimmed.why.clone(),
        });
    }
    // the file keeps only what differs from the default (ADR 0008)
    let value = value.filter(|value| written_as(value) != written_as(&setting.default));
    koema_config::set(&file, setting.path, value)
}

/// `item` as the file writes it, without the spaces and comments around it.
fn written_as(item: &Item) -> Option<String> {
    let mut value = item.as_value()?.clone();
    value.decor_mut().clear();
    Some(value.to_string())
}

/// The Painel's style sheet in `scheme`: the KoemaOS palette as named colours, then the rules.
/// A Tema never reaches the Painel de Configurações.
pub fn css(scheme: ColorScheme) -> String {
    css_with(scheme, &Accessibility::default())
}

/// [`css`] with Acessibilidade: the palette of alto contraste and the text at its scale.
pub fn css_with(scheme: ColorScheme, accessibility: &Accessibility) -> String {
    let palette = match accessibility.high_contrast {
        true => scheme.high_contrast_palette(),
        false => scheme.palette(),
    };
    let color = |name: &str, [r, g, b, _]: [f64; 4]| {
        let channel = |c: f64| (c * 255.0).round();
        format!(
            "@define-color koema_{name} rgb({}, {}, {});\n",
            channel(r),
            channel(g),
            channel(b)
        )
    };
    // the default papel de parede (the Plumagem of the scheme) at the top edge, where the Ilha floats
    let wallpaper = match scheme {
        ColorScheme::Dark => "@define-color koema_wallpaper rgb(12, 32, 56);\n",
        ColorScheme::Light => "@define-color koema_wallpaper rgb(232, 239, 248);\n",
    };
    [
        color("background", palette.background),
        color("text", palette.text),
        color("dimmed", palette.dimmed),
        color("border", palette.border),
        color("accent", palette.accent),
        color("on_accent", palette.on_accent),
        wallpaper.to_owned(),
        koema_shell::accessibility::scale_text(include_str!("painel.css"), accessibility.text_scale),
    ]
    .concat()
}
