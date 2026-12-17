//! `appearance.toml`: the papel de parede, which the Koema Shell draws, Acessibilidade, which
//! Koema Comp, the Koema Shell, the Painel de Configurações and the login and lock screens read, and
//! the level and the speed of the animations ([`Motion`]), which the first three read. Claro
//! ou escuro is not here: it is the Tema's ([`crate::shell::color_scheme`]); this file only has
//! the [`ColorScheme`], with the Moldura and the palette of each.

use std::path::Path;

use gettextrs::gettext;
use toml_edit::{Item, value};

use crate::{Key, Model, koema_comp::boolean};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Appearance {
    pub wallpaper: Wallpaper,
    pub accessibility: Accessibility,
    pub motion: Motion,
}

/// How much of the animations plays, whichever program draws them: Koema Comp's windows and Painéis,
/// the Koema Shell's and the Painel de Configurações' transitions.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AnimationLevel {
    /// All of them, and the Painel that opens from a Widget of the Ilha bounces a little.
    #[default]
    All,
    /// The same, without the bounce: nothing passes the size it is going to.
    Reduced,
    /// None: every change is drawn at its end at once.
    Off,
}

impl AnimationLevel {
    /// Each one as the file writes it.
    pub const VALUES: [(AnimationLevel, &'static str); 3] = [
        (AnimationLevel::All, "all"),
        (AnimationLevel::Reduced, "reduced"),
        (AnimationLevel::Off, "none"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(level, _)| *level == self)
            .expect("every level")
            .1
    }
}

/// `[motion]`: the level and the speed of the animations. It is read with "Menos movimento"
/// ([`Accessibility::reduce_motion`]), and the more restrictive of the two wins, see
/// [`Motion::in_force`]; what the file says is never changed by it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub level: AnimationLevel,
    /// How many times faster than usual: 1 is the usual, 2 takes half the time, 0.5 twice as long.
    pub speed: f64,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            level: AnimationLevel::All,
            speed: 1.0,
        }
    }
}

impl Motion {
    /// The speeds the file accepts.
    pub const SPEEDS: std::ops::RangeInclusive<f64> = 0.25..=4.0;

    /// What is in force once "Menos movimento" is counted: with it on nothing animates, as with the
    /// level "none". The speed stays.
    pub fn in_force(self, reduce_motion: bool) -> Self {
        match reduce_motion {
            true => Self {
                level: AnimationLevel::Off,
                ..self
            },
            false => self,
        }
    }

    /// Whether anything animates.
    pub fn animates(self) -> bool {
        self.level != AnimationLevel::Off
    }

    /// Whether a Painel that opens from a Widget of the Ilha passes its size a little before it
    /// settles.
    pub fn bounces(self) -> bool {
        self.level == AnimationLevel::All
    }

    /// What every duration is multiplied by: 1 over the speed, and 0, no time at all, when
    /// nothing animates.
    pub fn duration_factor(self) -> f64 {
        match self.animates() {
            true => 1.0 / self.speed,
            false => 0.0,
        }
    }
}

/// `[accessibility]`: for those who see little, or are bothered by movement. Here, with the
/// papel de parede, because Koema Comp, the Koema Shell, the Painel, the login and the lock screen
/// all read this file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Accessibility {
    /// 1.0, 1.25 or 1.5: how much bigger the text is.
    pub text_scale: f64,
    pub high_contrast: bool,
    pub reduce_motion: bool,
    /// Whether the leitor de tela (Orca) is on: Koema Comp starts it with the session and ends it when this is off.
    pub screen_reader: bool,
}

impl Default for Accessibility {
    fn default() -> Self {
        Self {
            text_scale: 1.0,
            high_contrast: false,
            reduce_motion: false,
            screen_reader: false,
        }
    }
}

/// Where the login screen keeps its `[accessibility]`: the one place the greeter user can read
/// and the people of the machine can write (see [`Accessibility::save_for_login`]).
pub const LOGIN_STATE_DIR: &str = "/var/lib/koema-login";

impl Accessibility {
    /// What the login screen follows from `dir` (as [`LOGIN_STATE_DIR`]): see
    /// [`Self::told_to_login`]; the defaults when there is nothing.
    pub fn for_login(dir: &Path) -> Self {
        Self::told_to_login(dir).unwrap_or_default()
    }

    /// What the `appearance.toml` of `dir` says in its `[accessibility]` table, or `None` when
    /// there is no such file, it is not valid TOML or it has no such table. That file is open to
    /// every user of the machine, so only the four options are taken from it: any other key or
    /// table is ignored, and an option whose value is not valid is its default.
    pub fn told_to_login(dir: &Path) -> Option<Self> {
        let file = dir.join(Appearance::FILE);
        // a read in the middle of a write may get the start of one content and the end of the
        // other ("screen_reader = fal"), and readers take no lock, which a user could hold to hang
        // the login screen: so it is read again before its options are taken for absent
        let document = (0..4).find_map(|_| {
            let text = crate::read_text(&file).ok()??;
            text.parse::<toml_edit::DocumentMut>().ok()
        })?;
        let table = document.get("accessibility")?.as_table_like()?;
        let mut told = Appearance::default();
        for (name, item) in table.iter() {
            if let Some(key) = Appearance::KEYS
                .iter()
                .find(|key| key.path == ["accessibility", name])
            {
                // a value that is not valid leaves the default
                let _ = (key.set)(&mut told, item);
            }
        }
        Some(told.accessibility)
    }

    /// Writes `screen_reader` to the `appearance.toml` of `dir`, the rest of the file as it is.
    pub fn save_screen_reader(dir: &Path, on: bool) -> Result<(), crate::FileError> {
        crate::set(
            &dir.join(Appearance::FILE),
            &["accessibility", "screen_reader"],
            Some(value(on)),
        )
    }

    /// Writes `[accessibility]` where the login screen reads it, over the file that is there.
    /// Fails when the file is not there: a folder that is not the package's is not ours to fill.
    ///
    /// The file is written in place, never through a new file renamed over it: it is open to
    /// every user, but the folder is the greeter user's, where the others cannot make a file.
    /// It always has the same length, [`LOGIN_FILE_SIZE`] (the four options take about a
    /// fifth of it; the rest is blank lines), written in one `write` on a file opened without
    /// truncating it. So it is never empty nor cut for a reader, and two writers at once (two
    /// sessions, the shortcut on the login screen) leave one of their two contents: a
    /// write-then-cut order would let the longer one be cut by the shorter and then extended
    /// with NULs. Only a file that others made longer is cut, once, to that length.
    ///
    /// shortcut: any local user may write this file, and the readers take only the four options
    /// from it (see [`Self::told_to_login`]); a per-user file with the newest one winning is
    /// the way out if that ever matters.
    pub fn save_for_login(&self, dir: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut text = format!(
            "[accessibility]\ntext_scale = {:?}\nhigh_contrast = {}\nreduce_motion = {}\nscreen_reader = {}\n",
            self.text_scale, self.high_contrast, self.reduce_motion, self.screen_reader
        );
        // text_scale is one of three values, so the text is far below the size; if it ever
        // were not, it is written whole and the file grows
        let size = text.len().max(LOGIN_FILE_SIZE);
        text.extend(std::iter::repeat_n('\n', size - text.len()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.join(Appearance::FILE))?;
        file.write_all(text.as_bytes())?;
        if file.metadata()?.len() > size as u64 {
            file.set_len(size as u64)?;
        }
        Ok(())
    }
}

/// The length of the login screen's file, always (see [`Accessibility::save_for_login`]).
pub const LOGIN_FILE_SIZE: usize = 512;

/// The values `text_scale` may have.
pub const TEXT_SCALES: [f64; 3] = [1.0, 1.25, 1.5];

/// `[wallpaper]`: the papel de parede on every monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wallpaper {
    /// The image file, absolute or relative to the configuration directory; empty for the solid
    /// colour alone; `None`, the key left out, for the Plumagem the Koema Shell carries, light or
    /// dark with the Tema.
    pub image: Option<String>,
    pub mode: Mode,
    /// Red, green and blue: the whole monitor without an image, and around an image that does
    /// not cover it.
    pub color: [u8; 3],
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self {
            image: None,
            mode: Mode::Fill,
            // a deep blue from the Koema palette's accent
            color: [0x24, 0x36, 0x4d],
        }
    }
}

/// How the image takes up a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Preencher: covers the monitor, cropping what is left over.
    Fill,
    /// Ajustar: the whole image, as big as fits, with the colour around it.
    Fit,
    /// Centralizar: the image at its own size, one image pixel to one monitor pixel.
    Center,
}

/// Claro ou escuro, which a Tema declares: what the Koema Shell, Koema Comp's Moldura, the Painel de
/// Configurações and the apps that follow the system all go by.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    /// Claro.
    Light,
    /// Escuro: also a Tema that declares nothing.
    #[default]
    Dark,
}

impl ColorScheme {
    /// What a Tema writes after `-koema-color-scheme:`: `light` or `dark`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

impl Appearance {
    /// The Moldura in `scheme`, in alto contraste or not as `appearance.toml` chooses.
    pub fn frame(&self, scheme: ColorScheme) -> Frame {
        match self.accessibility.high_contrast {
            true => scheme.high_contrast_frame(),
            false => scheme.frame(),
        }
    }

    /// The palette in `scheme`, in alto contraste or not as `appearance.toml` chooses.
    pub fn palette(&self, scheme: ColorScheme) -> Palette {
        match self.accessibility.high_contrast {
            true => scheme.high_contrast_palette(),
            false => scheme.palette(),
        }
    }
}

impl Model for Appearance {
    const FILE: &'static str = "appearance.toml";
    // the second control for claro ou escuro, from before the Tema was the only one
    const IGNORED: &'static [&'static [&'static str]] = &[&["color_scheme"]];
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: &["accessibility", "text_scale"],
            description: "O tamanho do texto: 1.0 (normal), 1.25 ou 1.5. Vale para o Koema Shell, o Painel, o login, o bloqueio e os aplicativos GTK. No CSS só o font-size em px é multiplicado; um Tema seu com outra unidade não muda.",
            get: |c| value(c.accessibility.text_scale),
            set: |c, item| {
                c.accessibility.text_scale = item
                    .as_float()
                    .or(item.as_integer().map(|n| n as f64))
                    .filter(|scale| TEXT_SCALES.contains(scale))
                    .ok_or_else(|| gettext("precisa ser 1.0, 1.25 ou 1.5"))?;
                Ok(())
            },
        },
        Key {
            path: &["accessibility", "high_contrast"],
            description: "Alto contraste: o Tema do Koema com texto de contraste alto, bordas visíveis e sem vidro nem desfoque atrás do texto, e as bordas das janelas mais fortes. Não vale para um Tema que é um arquivo CSS seu.",
            get: |c| value(c.accessibility.high_contrast),
            set: |c, item| {
                c.accessibility.high_contrast = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["accessibility", "reduce_motion"],
            description: "Menos movimento: desliga as animações do Koema Comp, do Koema Shell e do Painel, e as dos aplicativos, seja qual for o nível de [motion] (vale o mais restrito dos dois). O que está em [motion] e em [animations] fica como está.",
            get: |c| value(c.accessibility.reduce_motion),
            set: |c, item| {
                c.accessibility.reduce_motion = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["accessibility", "screen_reader"],
            description: "Se o leitor de tela (Orca) está ligado: o Koema Comp o inicia com a sessão e o encerra ao desligar; vale também para a tela de login. Atalho: Super+Alt+S.",
            get: |c| value(c.accessibility.screen_reader),
            set: |c, item| {
                c.accessibility.screen_reader = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["motion", "level"],
            description: "Quanto das animações acontece, no Koema Comp, no Koema Shell e no Painel de Configurações: \"all\" (todas, e o Painel que nasce de um Widget da Ilha passa um pouco do tamanho antes de assentar), \"reduced\" (reduzidas: as mesmas, sem esse quique) ou \"none\" (nenhuma: cada mudança aparece de uma vez). Com \"Menos movimento\" ligado, vale o mais restrito dos dois.",
            get: |c| value(c.motion.level.name()),
            set: |c, item| {
                c.motion.level = AnimationLevel::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"all\", \"reduced\" ou \"none\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["motion", "speed"],
            description: "A velocidade das animações, de 0.25 a 4: 1 é a normal, 2 leva metade do tempo e 0.5 o dobro. Vale no Koema Comp e nas transições de CSS do Koema Shell e do Painel de Configurações, as dos Temas também.",
            get: |c| value(c.motion.speed),
            set: |c, item| {
                c.motion.speed = item
                    .as_float()
                    .or(item.as_integer().map(|n| n as f64))
                    .filter(|speed| Motion::SPEEDS.contains(speed))
                    .ok_or_else(|| gettext("precisa ser um número de 0.25 a 4"))?;
                Ok(())
            },
        },
        Key {
            path: &["wallpaper", "image"],
            description: "A imagem do papel de parede: o caminho do arquivo, completo ou a partir de ~/.config/koema/; vazio (\"\") para só a cor; sem esta chave, a Plumagem do Koema, clara ou escura como o Tema.",
            get: |c| c.wallpaper.image.as_deref().map_or(Item::None, value),
            set: |c, item| {
                c.wallpaper.image = match item {
                    Item::None => None,
                    item => Some(
                        item.as_str()
                            .ok_or_else(|| gettext("precisa ser um texto entre aspas"))?
                            .to_owned(),
                    ),
                };
                Ok(())
            },
        },
        Key {
            path: &["wallpaper", "mode"],
            description: "Como a imagem ocupa o monitor: \"fill\" (preencher, cortando as sobras), \"fit\" (ajustar, inteira, com a cor em volta) ou \"center\" (centralizar, no tamanho original).",
            get: |c| {
                value(match c.wallpaper.mode {
                    Mode::Fill => "fill",
                    Mode::Fit => "fit",
                    Mode::Center => "center",
                })
            },
            set: |c, item| {
                c.wallpaper.mode = match item.as_str() {
                    Some("fill") => Mode::Fill,
                    Some("fit") => Mode::Fit,
                    Some("center") => Mode::Center,
                    _ => {
                        return Err(gettext(
                            "precisa ser \"fill\" (preencher), \"fit\" (ajustar) ou \"center\" (centralizar)",
                        ));
                    }
                };
                Ok(())
            },
        },
        Key {
            path: &["wallpaper", "color"],
            description: "A cor do fundo sem imagem e em volta dela, como \"#24364d\" (vermelho, verde e azul).",
            get: |c| {
                let [r, g, b] = c.wallpaper.color;
                value(format!("#{r:02x}{g:02x}{b:02x}"))
            },
            set: |c, item| {
                c.wallpaper.color = item
                    .as_str()
                    .and_then(hex_color)
                    .ok_or_else(|| gettext("precisa ser uma cor como \"#24364d\""))?;
                Ok(())
            },
        },
    ];
}

/// `#rrggbb`, in either case.
pub(crate) fn hex_color(text: &str) -> Option<[u8; 3]> {
    let hex = text
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.is_ascii())?;
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// Red, green, blue and alpha, from 0 to 1.
pub type Color = [f64; 4];

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, 1.0]
}

/// How Koema Comp draws the Moldura: its colours and the radius of its corners, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub bar: Color,
    /// The title and the button icons of the active window.
    pub title: Color,
    /// The title and the icons of an inactive window.
    pub inactive_title: Color,
    /// Over the bar, under a button with the pointer on it, and pressed.
    pub button_hover: Color,
    pub button_pressed: Color,
    pub close_hover: Color,
    pub close_pressed: Color,
    /// The close icon on its red background.
    pub close_icon: Color,
    /// The 1 px border just outside the window, highlighted on the active window.
    pub border: Color,
    pub active_border: Color,
    /// The shadow right outside the border, where it is strongest.
    pub shadow: Color,
    /// Square on a maximised window.
    pub corner_radius: f64,
}

/// The KoemaOS palette in one scheme, as in the Temas Koema Escuro and Koema Claro (whose bars
/// are translucent) and in the identity's `tokens.json`: the Moldura and the Painel de
/// Configurações are drawn in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Color,
    /// What a card of the Painel de Configurações is filled with, over the background.
    pub card: Color,
    pub text: Color,
    /// Text that matters less: a description, an inactive window's title.
    pub dimmed: Color,
    pub border: Color,
    /// The highlight: the active window's border, the option chosen.
    pub accent: Color,
    /// Text on a background of the accent.
    pub on_accent: Color,
}

const DARK_PALETTE: Palette = Palette {
    background: rgb(26, 31, 39),
    card: rgb(42, 49, 60),
    text: rgb(241, 244, 248),
    dimmed: rgb(169, 178, 191),
    border: rgb(50, 58, 70),
    accent: rgb(106, 174, 240),
    on_accent: rgb(11, 30, 54),
};

const LIGHT_PALETTE: Palette = Palette {
    background: rgb(243, 245, 248),
    card: rgb(255, 255, 255),
    text: rgb(27, 31, 36),
    dimmed: rgb(91, 100, 114),
    border: rgb(225, 230, 237),
    accent: rgb(31, 95, 168),
    on_accent: rgb(255, 255, 255),
};

// Alto contraste: every text colour on its background is at least 7 to 1 (WCAG AAA), and the
// borders are as strong as the text.
const DARK_HIGH_CONTRAST: Palette = Palette {
    background: rgb(0, 0, 0),
    card: rgb(0, 0, 0),
    text: rgb(255, 255, 255),
    dimmed: rgb(190, 190, 190),
    border: rgb(255, 255, 255),
    accent: rgb(130, 190, 255),
    on_accent: rgb(0, 0, 0),
};

const LIGHT_HIGH_CONTRAST: Palette = Palette {
    background: rgb(255, 255, 255),
    card: rgb(255, 255, 255),
    text: rgb(0, 0, 0),
    dimmed: rgb(64, 64, 64),
    border: rgb(0, 0, 0),
    accent: rgb(0, 64, 160),
    on_accent: rgb(255, 255, 255),
};

/// The Moldura in the palette of the Tema Koema Escuro.
const DARK: Frame = Frame {
    bar: DARK_PALETTE.background,
    title: DARK_PALETTE.text,
    inactive_title: DARK_PALETTE.dimmed,
    button_hover: [1.0, 1.0, 1.0, 0.10],
    button_pressed: [1.0, 1.0, 1.0, 0.05],
    close_hover: rgb(196, 43, 28),
    close_pressed: rgb(168, 36, 24),
    close_icon: rgb(255, 255, 255),
    border: DARK_PALETTE.border,
    active_border: DARK_PALETTE.accent,
    shadow: [0.0, 0.0, 0.0, 0.35],
    corner_radius: 8.0,
};

/// The Moldura in the palette of the Tema Koema Claro.
const LIGHT: Frame = Frame {
    bar: LIGHT_PALETTE.background,
    title: LIGHT_PALETTE.text,
    inactive_title: LIGHT_PALETTE.dimmed,
    // white over a light bar would not show
    button_hover: [0.0, 0.0, 0.0, 0.06],
    button_pressed: [0.0, 0.0, 0.0, 0.10],
    border: LIGHT_PALETTE.border,
    active_border: LIGHT_PALETTE.accent,
    shadow: [0.0, 0.0, 0.0, 0.20],
    ..DARK
};

impl ColorScheme {
    /// The Moldura in this scheme.
    pub fn frame(self) -> Frame {
        match self {
            Self::Light => LIGHT,
            Self::Dark => DARK,
        }
    }

    /// The KoemaOS palette in this scheme.
    pub fn palette(self) -> Palette {
        match self {
            Self::Light => LIGHT_PALETTE,
            Self::Dark => DARK_PALETTE,
        }
    }

    /// The palette of the alto contraste variant of this scheme.
    pub fn high_contrast_palette(self) -> Palette {
        match self {
            Self::Light => LIGHT_HIGH_CONTRAST,
            Self::Dark => DARK_HIGH_CONTRAST,
        }
    }

    /// The Moldura in this scheme's alto contraste variant: the bar in its palette, and the
    /// borders strong, the active window's in the highlight.
    pub fn high_contrast_frame(self) -> Frame {
        let palette = self.high_contrast_palette();
        Frame {
            bar: palette.background,
            title: palette.text,
            inactive_title: palette.dimmed,
            border: palette.dimmed,
            active_border: palette.accent,
            ..self.frame()
        }
    }
}
