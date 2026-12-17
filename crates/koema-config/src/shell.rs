//! `shell.toml`: what the Koema Shell reads, and the Tema in it, which is also what says claro ou
//! escuro to Koema Comp, the Painel de Configurações and the apps.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use toml_edit::value;

use crate::{Key, Model, appearance::ColorScheme};

/// Where a Tema chosen by a relative path is, in the configuration directory.
pub const THEMES_DIR: &str = "themes";

/// The built-in Temas, by the name `theme` chooses them with, each with its claro ou escuro. The
/// first is the default, the one an empty `theme` chooses.
pub const BUILTIN_THEMES: [(&str, ColorScheme); 2] = [
    ("Koema Escuro", ColorScheme::Dark),
    ("Koema Claro", ColorScheme::Light),
];

/// The property a Tema uses to say whether it is claro ou escuro: `light` or `dark`, in any rule.
pub const COLOR_SCHEME_PROPERTY: &str = "-koema-color-scheme";

/// The file of the Tema `theme` chooses in `dir`, `None` for a built-in. An absolute path replaces
/// the folder.
pub fn theme_file(dir: &Path, theme: &str) -> Option<PathBuf> {
    let builtin = BUILTIN_THEMES.iter().any(|(name, _)| *name == theme);
    (!builtin).then(|| dir.join(THEMES_DIR).join(theme))
}

/// Claro ou escuro of the Tema `theme` chooses in `dir`, an empty one being the default Tema: the
/// one the built-in is, or the one the file declares. A Tema that declares nothing, or whose file
/// is not there, is dark.
///
/// This is the one rule, and every reader of it (Koema Comp, which cannot read CSS, the Koema Shell,
/// the Painel de Configurações, the lock screen) goes by this function, so they never differ: it
/// depends on `shell.toml` and on the chosen file alone. Whether the CSS of the Tema is right does
/// not count: the Koema Shell keeps the look of the Tema in force while the chosen one has an
/// error, but claro ou escuro is the chosen file's to say.
pub fn color_scheme(dir: &Path, theme: &str) -> ColorScheme {
    let theme = if theme.is_empty() {
        BUILTIN_THEMES[0].0
    } else {
        theme
    };
    match theme_file(dir, theme) {
        None => BUILTIN_THEMES
            .iter()
            .find(|(name, _)| *name == theme)
            .map_or_else(ColorScheme::default, |t| t.1),
        Some(file) => crate::read_text(&file)
            .ok()
            .flatten()
            .and_then(|css| declared_scheme(&css))
            .unwrap_or_default(),
    }
}

/// [`color_scheme`] of the Tema `shell.toml` in `dir` chooses: what Koema Comp, the Painel de
/// Configurações and the lock screen read, when they are not the Koema Shell.
pub fn chosen_color_scheme(dir: &Path) -> ColorScheme {
    color_scheme(dir, &crate::load(dir, &Shell::default()).config.theme)
}

/// What the CSS of a Tema says with [`COLOR_SCHEME_PROPERTY`]: `None` when it says nothing, or a
/// value that is not `light` or `dark`. The first valid declaration counts, comments aside.
pub fn declared_scheme(css: &str) -> Option<ColorScheme> {
    let mut text = String::new();
    let mut rest = css;
    while let Some(open) = rest.find("/*") {
        text.push_str(&rest[..open]);
        rest = rest[open + 2..].split_once("*/").map_or("", |(_, after)| after);
    }
    text.push_str(rest);
    text.match_indices(COLOR_SCHEME_PROPERTY).find_map(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + COLOR_SCHEME_PROPERTY.len()..]
            .trim_start()
            .strip_prefix(':')?;
        let value = after.split([';', '}']).next()?.trim();
        // not the end of a longer name: `x-koema-color-scheme`
        before
            .is_none_or(|c| c.is_whitespace() || c == '{' || c == ';')
            .then(|| ColorScheme::parse(value))
            .flatten()
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shell {
    /// A built-in Tema's name, or a CSS file's path, relative to `themes/`; empty, the first
    /// built-in ([`BUILTIN_THEMES`]). The Tema also says claro ou escuro ([`color_scheme`]).
    pub theme: String,
    /// From 0 to 1: multiplies the strength of the Desfoque the Tema declares for each element;
    /// 0 turns the Desfoque off.
    pub blur_strength: f64,
    pub clock: Clock,
    /// Whether the Barra de Tarefas shows the Áreas de Trabalho of its monitor.
    pub workspace_switcher: bool,
    pub taskbar_alignment: Alignment,
    pub taskbar_size: Size,
    /// Whether the Koema Shell looks for the system's updates by itself and tells of them.
    pub updates_notice: bool,
}

impl Default for Shell {
    fn default() -> Self {
        Self {
            theme: String::new(),
            blur_strength: 1.0,
            clock: Clock::default(),
            workspace_switcher: true,
            taskbar_alignment: Alignment::default(),
            taskbar_size: Size::default(),
            updates_notice: true,
        }
    }
}

/// What the clock on the Barra de Tarefas shows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    /// The time in 24 hours over the date, as before the key existed.
    #[default]
    Hours24Date,
    Hours24,
    /// The time in 12 hours, with AM or PM, over the date.
    Hours12Date,
    Hours12,
}

impl Clock {
    /// Each format as the file writes it.
    pub const VALUES: [(Clock, &'static str); 4] = [
        (Clock::Hours24Date, "24h-date"),
        (Clock::Hours24, "24h"),
        (Clock::Hours12Date, "12h-date"),
        (Clock::Hours12, "12h"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(c, _)| *c == self)
            .expect("every format")
            .1
    }
}

/// Where the Menu Iniciar button, the alternador de Áreas de Trabalho and the apps are on the
/// Barra de Tarefas.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    /// As before the key existed.
    #[default]
    Center,
    Left,
}

impl Alignment {
    /// Each one as the file writes it.
    pub const VALUES: [(Alignment, &'static str); 2] =
        [(Alignment::Center, "center"), (Alignment::Left, "left")];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(a, _)| *a == self)
            .expect("every one")
            .1
    }
}

/// How high the Barra de Tarefas is, and its icons with it: the Tema says how much each is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    /// As before the key existed.
    #[default]
    Medium,
    Large,
}

impl Size {
    /// Each one as the file writes it.
    pub const VALUES: [(Size, &'static str); 3] = [
        (Size::Small, "small"),
        (Size::Medium, "medium"),
        (Size::Large, "large"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(s, _)| *s == self)
            .expect("every one")
            .1
    }
}

impl Model for Shell {
    const FILE: &'static str = "shell.toml";
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: &["theme"],
            description: "O Tema: a aparência da Barra de Tarefas e dos Painéis e também o claro ou escuro da sessão (a Moldura das janelas, o Painel de Configurações e os aplicativos). O nome de um embutido (\"Koema Escuro\", \"Koema Claro\") ou o caminho de um arquivo CSS em themes/, que diz se é claro ou escuro com -koema-color-scheme (sem dizer, é escuro). Vazio: o Koema Escuro.",
            get: |c| value(c.theme.as_str()),
            set: |c, item| {
                c.theme = item
                    .as_str()
                    .ok_or_else(|| gettext("precisa ser um texto entre aspas"))?
                    .to_owned();
                Ok(())
            },
        },
        Key {
            path: &["blur_strength"],
            description: "A força do Desfoque da Barra de Tarefas e dos Painéis, de 0 (desligado) a 1 (a que o Tema declara).",
            get: |c| value(c.blur_strength),
            set: |c, item| {
                // `0` and `1` are TOML integers
                c.blur_strength = item
                    .as_float()
                    .or_else(|| item.as_integer().map(|n| n as f64))
                    .filter(|strength| (0.0..=1.0).contains(strength))
                    .ok_or_else(|| gettext("precisa ser um número de 0 a 1"))?;
                Ok(())
            },
        },
        Key {
            path: &["clock"],
            description: "O relógio da Barra de Tarefas e da Ilha: \"24h-date\" (24 horas e a data), \"24h\" (só a hora), \"12h-date\" (12 horas, com AM e PM, e a data) ou \"12h\".",
            get: |c| value(c.clock.name()),
            set: |c, item| {
                c.clock = Clock::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"24h-date\", \"24h\", \"12h-date\" ou \"12h\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["workspace_switcher"],
            description: "Se a Barra de Tarefas mostra o alternador de Áreas de Trabalho: um botão por Área do monitor, depois do botão do Menu Iniciar.",
            get: |c| value(c.workspace_switcher),
            set: |c, item| {
                c.workspace_switcher = crate::koema_comp::boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["taskbar_alignment"],
            description: "Onde ficam o botão do Menu Iniciar, o alternador de Áreas de Trabalho e os aplicativos na Barra de Tarefas: \"center\" (ao centro) ou \"left\" (à esquerda).",
            get: |c| value(c.taskbar_alignment.name()),
            set: |c, item| {
                c.taskbar_alignment = Alignment::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"center\" ou \"left\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["taskbar_size"],
            description: "O tamanho da Barra de Tarefas e dos ícones dela: \"small\" (pequena), \"medium\" (média) ou \"large\" (grande). A altura e o tamanho dos ícones de cada um são do Tema.",
            get: |c| value(c.taskbar_size.name()),
            set: |c, item| {
                c.taskbar_size = Size::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"small\", \"medium\" ou \"large\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["updates_notice"],
            description: "Se o Koema Shell procura sozinho as atualizações do sistema (uns minutos depois da entrada na sessão e depois uma vez por dia) e avisa quando há. Com false, só a página Atualizações do Painel de Configurações procura. Lida quando o Koema Shell inicia: mudar vale na próxima entrada na sessão.",
            get: |c| value(c.updates_notice),
            set: |c, item| {
                c.updates_notice = crate::koema_comp::boolean(item)?;
                Ok(())
            },
        },
    ];
}
