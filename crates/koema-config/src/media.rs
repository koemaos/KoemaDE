//! `media.toml`: what the Ilha's media Widget may fetch from the internet, and how it shows the
//! lyrics.
//!
//! ```toml
//! cover = true              # fetch the cover a player names by an https address
//! lyrics = false            # show the lyrics of what plays: the ones the player announces
//! lyrics_search = false     # inside it: look up on the internet the ones that are missing (lrclib.net)
//! lyrics_in_title = false   # the sung line takes the place of the song's name
//! lyrics_size = "medium"    # "small", "medium" or "large"
//! lyrics_width = "follow"   # "follow", "short", "medium" or "long"
//! lyrics_color = "text"     # "text", "accent" or "#rrggbb"
//! lyrics_apps = ["org.example.Player"]       # the applications seen playing
//! lyrics_apps_off = ["org.example.Player"]   # those among them whose lyrics are not looked for
//! ```
//!
//! Every key is optional; a key that is not valid keeps the value in force. The covers are on and
//! the lyrics off while the file says nothing.

use std::path::Path;

use gettextrs::gettext;
use toml_edit::{Item, value};

use crate::{FileError, Key, Model, koema_comp::boolean, set, set_all};

/// How many applications the list keeps.
pub const MAX_APPS: usize = 12;
/// The longest name of an application that is believed.
const LONGEST_APP: usize = 120;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

impl Size {
    pub const VALUES: [(Size, &'static str); 3] =
        [(Size::Small, "small"), (Size::Medium, "medium"), (Size::Large, "large")];
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// As wide as the line, up to the most the Ilha allows.
    #[default]
    Follow,
    Short,
    Medium,
    Long,
}

impl Width {
    pub const VALUES: [(Width, &'static str); 4] = [
        (Width::Follow, "follow"),
        (Width::Short, "short"),
        (Width::Medium, "medium"),
        (Width::Long, "long"),
    ];
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Color {
    /// The colour of the Ilha's text.
    #[default]
    Text,
    /// The system's accent colour.
    Accent,
    /// `#rrggbb`.
    Custom(String),
}

impl Color {
    pub fn name(&self) -> &str {
        match self {
            Color::Text => "text",
            Color::Accent => "accent",
            Color::Custom(hex) => hex,
        }
    }

    fn parse(text: &str) -> Option<Color> {
        match text {
            "text" => Some(Color::Text),
            "accent" => Some(Color::Accent),
            hex if hex.len() == 7
                && hex.starts_with('#')
                && hex[1..].chars().all(|c| c.is_ascii_hexdigit()) =>
            {
                Some(Color::Custom(hex.to_ascii_lowercase()))
            }
            _ => None,
        }
    }
}

/// What `media.toml` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub cover: bool,
    pub lyrics: bool,
    /// Only with `lyrics` on: ask the lyrics' service for the songs whose player announced none.
    pub lyrics_search: bool,
    pub lyrics_in_title: bool,
    pub size: Size,
    pub width: Width,
    pub color: Color,
    /// The applications seen playing, oldest first.
    pub apps: Vec<String>,
    /// Those of `apps` the lyrics are not looked for.
    pub apps_off: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cover: true,
            lyrics: false,
            lyrics_search: false,
            lyrics_in_title: false,
            size: Size::default(),
            width: Width::default(),
            color: Color::default(),
            apps: Vec::new(),
            apps_off: Vec::new(),
        }
    }
}

impl Options {
    /// Whether the lyrics of `app` are looked for: any application not turned off.
    pub fn app_on(&self, app: &str) -> bool {
        !self.apps_off.iter().any(|off| off == app)
    }

    /// `app` noted as seen playing, on; the oldest one that is on leaves when the list is full
    /// (those turned off stay). Whether the list changed.
    pub fn note_app(&mut self, app: &str) -> bool {
        if app.is_empty() || app.chars().count() > LONGEST_APP || self.apps.iter().any(|a| a == app) {
            return false;
        }
        if self.apps.len() >= MAX_APPS {
            match self.apps.iter().position(|a| self.app_on(a)) {
                Some(first) => {
                    self.apps.remove(first);
                }
                None => return false,
            }
        }
        self.apps.push(app.to_owned());
        true
    }
}

fn strings(list: &[String]) -> Item {
    value(list.iter().collect::<toml_edit::Array>())
}

fn read_strings(item: &Item) -> Result<Vec<String>, String> {
    let not_list = || gettext("precisa ser uma lista de nomes entre aspas");
    let mut names: Vec<String> = Vec::new();
    for name in item.as_array().ok_or_else(not_list)? {
        let name = name.as_str().ok_or_else(not_list)?;
        if !name.is_empty() && name.chars().count() <= LONGEST_APP && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names.truncate(MAX_APPS);
    Ok(names)
}

fn choice<T: Copy>(item: &Item, values: &[(T, &'static str)]) -> Result<T, String> {
    let text = item.as_str().unwrap_or_default();
    values.iter().find(|(_, name)| *name == text).map(|(v, _)| *v).ok_or_else(|| {
        let names: Vec<String> = values.iter().map(|(_, name)| format!("\"{name}\"")).collect();
        format!("{} {}", gettext("precisa ser um de"), names.join(", "))
    })
}

fn name<T: Copy + PartialEq>(values: &[(T, &'static str)], which: T) -> &'static str {
    values.iter().find(|(v, _)| *v == which).expect("every choice").1
}

/// Puts `options` into `file`, the keys that differ from the usual only, the others taken out of
/// it; what the file already holds (comments, order, unknown keys) is kept. Not the list of
/// applications seen: [`save_apps`] writes that.
pub fn save(file: &Path, options: &Options) -> Result<(), FileError> {
    let usual = Options::default();
    let flag = |new: bool, usual: bool| (new != usual).then(|| value(new));
    let text = |new: &str, usual: &str| (new != usual).then(|| value(new));
    let changes: [(&[&str], Option<Item>); 8] = [
        (&["cover"], flag(options.cover, usual.cover)),
        (&["lyrics"], flag(options.lyrics, usual.lyrics)),
        (&["lyrics_search"], flag(options.lyrics_search, usual.lyrics_search)),
        (&["lyrics_in_title"], flag(options.lyrics_in_title, usual.lyrics_in_title)),
        (&["lyrics_size"], text(name(&Size::VALUES, options.size), name(&Size::VALUES, usual.size))),
        (&["lyrics_width"], text(name(&Width::VALUES, options.width), name(&Width::VALUES, usual.width))),
        (&["lyrics_color"], text(options.color.name(), usual.color.name())),
        (
            &["lyrics_apps_off"],
            (!options.apps_off.is_empty()).then(|| strings(&options.apps_off)),
        ),
    ];
    set_all(file, &changes)
}

/// Writes the applications seen playing, and only those.
pub fn save_apps(file: &Path, apps: &[String]) -> Result<(), FileError> {
    set(file, &["lyrics_apps"], (!apps.is_empty()).then(|| strings(apps)))
}

impl Model for Options {
    const FILE: &'static str = "media.toml";
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: &["cover"],
            description: "Se o Widget de mídia baixa a capa que o tocador anuncia por um endereço https (ligado sem a chave). Só https, nunca endereço da rede de casa ou desta máquina, e só imagem; desligado, nada é pedido.",
            get: |c| value(c.cover),
            set: |c, item| {
                c.cover = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics"],
            description: "Se a Ilha mostra a letra do que toca (desligado sem a chave): a que o próprio tocador anuncia, a linha cantada na Ilha e a inteira no Painel de mídia. Sozinha, nunca vai à rede.",
            get: |c| value(c.lyrics),
            set: |c, item| {
                c.lyrics = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_search"],
            description: "Só com lyrics ligado: se a Ilha busca no lrclib.net as letras que o tocador não anuncia (desligado sem a chave). Ligado, o título, o artista e a duração da música vão ao lrclib.net.",
            get: |c| value(c.lyrics_search),
            set: |c, item| {
                c.lyrics_search = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_in_title"],
            description: "Se a linha cantada toma o lugar do nome da música no Widget de mídia (desligado sem a chave).",
            get: |c| value(c.lyrics_in_title),
            set: |c, item| {
                c.lyrics_in_title = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_size"],
            description: "O tamanho da linha cantada: \"small\", \"medium\" ou \"large\" (\"medium\" sem a chave).",
            get: |c| value(name(&Size::VALUES, c.size)),
            set: |c, item| {
                c.size = choice(item, &Size::VALUES)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_width"],
            description: "A largura da linha cantada: \"follow\" (a da linha), \"short\", \"medium\" ou \"long\" (\"follow\" sem a chave).",
            get: |c| value(name(&Width::VALUES, c.width)),
            set: |c, item| {
                c.width = choice(item, &Width::VALUES)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_color"],
            description: "A cor da linha cantada: \"text\" (a do texto da Ilha), \"accent\" (o destaque do sistema) ou \"#rrggbb\" (\"text\" sem a chave).",
            get: |c| value(c.color.name()),
            set: |c, item| {
                c.color = item
                    .as_str()
                    .and_then(Color::parse)
                    .ok_or_else(|| gettext("precisa ser \"text\", \"accent\" ou \"#rrggbb\""))?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_apps"],
            description: "Os aplicativos vistos tocando, no máximo 12; a Ilha anota cada novo aqui. Não é preciso editar.",
            get: |c| strings(&c.apps),
            set: |c, item| {
                c.apps = read_strings(item)?;
                Ok(())
            },
        },
        Key {
            path: &["lyrics_apps_off"],
            description: "Os aplicativos de lyrics_apps cuja letra não é procurada: nada das músicas deles vai à internet.",
            get: |c| strings(&c.apps_off),
            set: |c, item| {
                c.apps_off = read_strings(item)?;
                Ok(())
            },
        },
    ];
}
