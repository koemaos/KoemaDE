//! `shell.toml`: what the Koema Shell reads.

use gettextrs::gettext;
use toml_edit::value;

use crate::{Key, Model};

#[derive(Debug, Clone, PartialEq)]
pub struct Shell {
    /// A built-in Tema's name, or a CSS file's path, relative to `themes/`; empty, the built-in
    /// that goes with claro ou escuro.
    pub theme: String,
    /// From 0 to 1: multiplies the strength of the Desfoque the Tema declares for each element;
    /// 0 turns the Desfoque off.
    pub blur_strength: f64,
    pub clock: Clock,
    /// Whether the Barra de Tarefas shows the Áreas de Trabalho of its monitor.
    pub workspace_switcher: bool,
    pub taskbar_alignment: Alignment,
    pub taskbar_size: Size,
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
            description: "O Tema da Barra de Tarefas e dos Painéis: o nome de um embutido (\"Koema Escuro\", \"Koema Claro\") ou o caminho de um arquivo CSS em themes/. Vazio: o embutido que acompanha claro ou escuro, de appearance.toml.",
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
                c.workspace_switcher = crate::koemawm::boolean(item)?;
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
    ];
}
