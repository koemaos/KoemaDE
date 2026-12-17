//! Which Tema is in force: the one the configuration file `shell.toml` chooses, by the name of a
//! built-in Tema or the path of a CSS file, once GTK's parser finds no error in it; with none
//! chosen, Koema Escuro. A Tema also declares whether it is claro ou escuro (the only control of
//! it: Koema Comp's Moldura, the Painel de Configurações and the apps follow), the Desfoque or
//! Vidro Líquido of named elements and the Menu Iniciar button's symbol, in `-koema-`
//! properties GTK never sees.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Mutex, PoisonError},
};

use gettextrs::gettext;
use gtk4::{
    self as gtk,
    glib::{self, translate::FromGlibPtrFull},
};
use koema_config::{
    Model,
    appearance::{Accessibility, Appearance, ColorScheme, Motion, Wallpaper},
    shell::{COLOR_SCHEME_PROPERTY, Shell, declared_scheme},
};

use koema_config::{FileError, noop};

/// The Koema Shell's configuration file, in the configuration directory.
pub const CONFIG_FILE: &str = Shell::FILE;
/// Where a Tema chosen by a relative path is, in the configuration directory.
pub const THEMES_DIR: &str = koema_config::shell::THEMES_DIR;
/// The built-in Temas, by the name the configuration chooses them with, each with its CSS and
/// its Koema symbol for the Menu Iniciar button, an SVG. The first is the default. Their names
/// and their claro ou escuro are [`koema_config::shell::BUILTIN_THEMES`], which Koema Comp goes by.
pub const BUILTIN: [(&str, &str, &[u8]); 2] = [
    (
        "Koema Escuro",
        include_str!("../themes/koema-escuro.css"),
        include_bytes!("../themes/koema-escuro-start.svg"),
    ),
    (
        "Koema Claro",
        include_str!("../themes/koema-claro.css"),
        include_bytes!("../themes/koema-claro-start.svg"),
    ),
];

/// The Ilha's style under every Tema, the shell's and the Painel de Configurações' preview's: Koema
/// Escuro's `.island` rules, opaque, as there is no Desfoque behind them, and the rules of the
/// icon of a layout (`.layout-glyph`), which the Widget of the Tiling draws in the Ilha without
/// being under an `.island` class. A Tema written before the Ilha existed, or one that styles only
/// part of it, still gives it Koema Escuro's look.
pub fn island_fallback() -> String {
    koema_escuro_rules(|rule| rule.starts_with(".island") || rule.starts_with(".layout-glyph"))
        + "\n.island { background: rgb(26, 31, 39); }\n"
}

/// Koema Escuro's rules of the icon of a layout (`.layout-glyph`) alone, for where the same icon is
/// drawn outside the Shell, as the Painel de Configurações' Galeria de Widgets does: one place that
/// says how it looks, the Tema's.
pub fn layout_glyph_rules() -> String {
    koema_escuro_rules(|rule| rule.starts_with(".layout-glyph"))
}

/// The rules of Koema Escuro, in its order, that `keep` says yes to (each starting at its selector).
fn koema_escuro_rules(keep: impl Fn(&str) -> bool) -> String {
    let (name, css, _) = BUILTIN[0];
    let (css, ..) = extract(Path::new(name), css);
    (without_comments(&css).split_inclusive('}'))
        .filter(|rule| keep(rule.trim_start()))
        .collect()
}

/// The property that sets the Menu Iniciar button's symbol, on `.taskbar-start-button`.
const START_SYMBOL: &str = "-koema-start-symbol";

/// The Menu Iniciar button's symbol in force.
#[derive(Clone, Debug, PartialEq)]
pub enum StartSymbol {
    /// A built-in Tema's, embedded in the shell: Koema Escuro's for a Tema that sets none.
    Builtin(&'static [u8]),
    /// The image file a Tema sets with `-koema-start-symbol: url("…")`, relative to the Tema's
    /// folder.
    File(PathBuf),
}

/// An SVG for the Menu Iniciar button, drawn by GTK itself, sharp at any size, or why it did not
/// load.
pub fn load_symbol(svg: &[u8]) -> Result<gtk::Svg, String> {
    use gtk::prelude::*;
    let paintable = gtk::Svg::new();
    let error = Rc::new(std::cell::Cell::new(None));
    let handler = paintable.connect_error(glib::clone!(
        #[strong]
        error,
        move |_, e| error.set(Some(e.to_string()))
    ));
    paintable.load_from_bytes(&glib::Bytes::from(svg));
    paintable.disconnect(handler);
    match error.take() {
        Some(error) => Err(error),
        None => Ok(paintable),
    }
}

/// The named elements, by CSS class, that a `-koema-` property may sit on. Each Painel and menu
/// with a Desfoque adds its class here, as the faixa de erros does.
pub const ELEMENTS: [&str; 8] = [
    "taskbar",
    "island",
    "calendar-panel",
    "quick-settings",
    "widget-panel",
    "start-menu",
    "config-errors",
    "notification",
];

/// Koema Comp's strongest Desfoque, in its steps (`koema_comp::blur::MAX_STRENGTH`).
pub const MAX_BLUR_STEPS: u32 = 8;

/// The Desfoque a Tema declares for an element: `-koema-blur-strength`, from 0 to 1, and
/// `-koema-blur-corner-radius`, in px; with `-koema-glass: on`, the Vidro Líquido over it; and
/// the [`Tone`] of what it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blur {
    pub strength: f64,
    pub corner_radius: u32,
    pub glass: Option<Glass>,
    pub tone: Tone,
}

/// The luminosity and the saturation a Tema gives the blurred background before the element's own
/// tint is drawn over it, by `-koema-blur-luminance` (the target, from 0 to 1),
/// `-koema-blur-luminance-strength` (from 0 to 1) and `-koema-blur-saturation` (from 0 to
/// [`Tone::MAX_SATURATION`]). A Tema that declares none of them is [`Tone::default`]: nothing
/// changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// The luminance the background is pulled toward, 0 black to 1 white.
    pub luminance: f64,
    /// How far it goes there: 0 not at all, 1 all the way.
    pub strength: f64,
    /// A factor: 1 keeps the colours, 0 makes them grey, above 1 makes them more vivid.
    pub saturation: f64,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            luminance: 0.5,
            strength: 0.0,
            saturation: 1.0,
        }
    }
}

impl Tone {
    /// The most `-koema-blur-saturation` takes, Koema Comp's own limit (`koema_comp::blur::Tone`).
    pub const MAX_SATURATION: f64 = 2.0;

    /// The luminance, the strength and the saturation in thousandths, as the Protocolo Koema
    /// takes them.
    pub fn thousandths(&self) -> (u32, u32, u32) {
        let thousandths = |fraction: f64| (fraction * 1000.0).round() as u32;
        (
            thousandths(self.luminance),
            thousandths(self.strength),
            thousandths(self.saturation),
        )
    }
}

/// The Desfoque under the glass when the Tema declares no `-koema-blur-strength`: the built-in
/// Temas' 3 of Koema Comp's steps.
pub const GLASS_BLUR_STRENGTH: f64 = 0.375;

impl Blur {
    /// The strength in Koema Comp's steps: the Tema's 0 to 1 in eighths, rounded.
    pub fn steps(&self) -> u32 {
        (self.strength * MAX_BLUR_STEPS as f64).round() as u32
    }

    /// What to ask of a Koema Comp that offers the Vidro Líquido or, when `glass_offered` is false,
    /// only the Desfoque: then the glass is the Desfoque under it. `None` when nothing is left to
    /// draw.
    pub fn as_offered(self, glass_offered: bool) -> Option<Blur> {
        let blur = Blur {
            glass: self.glass.filter(|_| glass_offered),
            ..self
        };
        (blur.steps() > 0 || blur.glass.is_some()).then_some(blur)
    }
}

/// The Vidro Líquido a Tema declares for an element, by its `-koema-glass-` properties:
/// intensities from 0 to 1, lengths in px, colours `0xRRGGBBAA`. Each one it leaves out is
/// [`Glass::default`]'s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub refraction: f64,
    pub refraction_width: u32,
    pub rim: f64,
    pub rim_width: u32,
    pub rim_color: u32,
    pub shadow: f64,
    pub shadow_color: u32,
    pub shadow_size: u32,
}

impl Default for Glass {
    // seen in the pictures under the built-in Temas, which raise the
    // refraction to 1 so it shows under their background
    fn default() -> Self {
        Self {
            refraction: 0.5,
            refraction_width: 12,
            rim: 0.6,
            rim_width: 3,
            rim_color: 0xffffffff,
            shadow: 0.35,
            shadow_color: 0x000000ff,
            shadow_size: 16,
        }
    }
}

#[derive(Clone)]
pub struct Themes {
    /// `~/.config/koema/`.
    dir: PathBuf,
    /// `shell.toml` and `appearance.toml` in force.
    shell: Shell,
    appearance: Appearance,
    /// As it goes to GTK, without the `-koema-` declarations.
    css: String,
    /// What the `-koema-` declarations say, by element.
    blurs: HashMap<String, Blur>,
    /// The Tema file the configuration chose, also when it could not be put in force.
    file: Option<PathBuf>,
    start_symbol: StartSymbol,
    /// Claro ou escuro, the one of the Tema in force.
    scheme: ColorScheme,
}

impl Themes {
    /// Koema Escuro in force, until [`Themes::reload`] reads the configuration in `dir`.
    pub fn new(dir: PathBuf) -> Self {
        let (css, blurs, _, _) = extract(Path::new(BUILTIN[0].0), BUILTIN[0].1);
        Self {
            dir,
            shell: Shell::default(),
            appearance: Appearance::default(),
            css,
            blurs,
            file: None,
            start_symbol: StartSymbol::Builtin(BUILTIN[0].2),
            scheme: declared_scheme(BUILTIN[0].1).unwrap_or_default(),
        }
    }

    /// The Menu Iniciar button's symbol in force.
    pub fn start_symbol(&self) -> &StartSymbol {
        &self.start_symbol
    }

    /// The Desfoque the Tema in force declares for `element`, a class of [`ELEMENTS`], times the
    /// general strength of `shell.toml`; `None` also when it comes to less than one of
    /// Koema Comp's steps and has no glass over it.
    pub fn blur(&self, element: &str) -> Option<Blur> {
        let declared = self.blurs.get(element)?;
        Blur {
            strength: declared.strength * self.shell.blur_strength,
            ..*declared
        }
        .as_offered(true)
    }

    /// The CSS of the Tema in force, as it goes to GTK.
    pub fn css(&self) -> &str {
        &self.css
    }

    /// Claro ou escuro, as the Tema in force declares it.
    pub fn color_scheme(&self) -> ColorScheme {
        self.scheme
    }

    /// Acessibilidade, as `appearance.toml` chooses it.
    pub fn accessibility(&self) -> Accessibility {
        self.appearance.accessibility
    }

    /// The level and the speed of the animations, as `appearance.toml` chooses them (not yet
    /// counted with "Menos movimento": see [`Motion::in_force`]).
    pub fn motion(&self) -> Motion {
        self.appearance.motion
    }

    /// The clock's format, as `shell.toml` chooses it.
    pub fn clock(&self) -> koema_config::shell::Clock {
        self.shell.clock
    }

    /// Whether `shell.toml` wants the alternador de Áreas de Trabalho on the bar.
    pub fn workspace_switcher(&self) -> bool {
        self.shell.workspace_switcher
    }

    /// The alignment and the size of the Barra de Tarefas, as `shell.toml` chooses them.
    pub fn taskbar_layout(&self) -> (koema_config::shell::Alignment, koema_config::shell::Size) {
        (self.shell.taskbar_alignment, self.shell.taskbar_size)
    }

    /// The papel de parede `appearance.toml` chooses.
    pub fn wallpaper(&self) -> &Wallpaper {
        &self.appearance.wallpaper
    }

    /// The files whose saving calls for a [`Themes::reload`]: the configuration files and the
    /// chosen Tema file, existing or not.
    pub fn watched(&self) -> Vec<PathBuf> {
        [CONFIG_FILE, Appearance::FILE]
            .map(|file| self.dir.join(file))
            .into_iter()
            .chain(self.file.clone())
            .flat_map(koema_config::watched)
            .collect()
    }

    /// Reads the configuration and the Tema it chooses again. `Ok(true)` when the CSS in force
    /// changed. A configuration key with an error keeps its value in force while the rest
    /// applies; a Tema with an error leaves the one in force as it was, but for claro ou escuro, which
    /// is the chosen file's.
    pub fn reload(&mut self) -> Result<bool, Vec<FileError>> {
        let shell = koema_config::load(&self.dir, &self.shell);
        let appearance = koema_config::load(&self.dir, &self.appearance);
        for warning in shell.warnings.iter().chain(&appearance.warnings) {
            eprintln!("{} {warning}", gettext("Koema Shell: aviso de configuração:"));
        }
        let mut errors = shell.errors;
        errors.extend(appearance.errors);
        self.shell = shell.config;
        self.appearance = appearance.config;
        match self.put_tema_in_force() {
            Ok(_) if !errors.is_empty() => Err(errors),
            Ok(changed) => Ok(changed),
            Err(tema) => Err(errors.into_iter().chain(tema).collect()),
        }
    }

    /// Reads the Tema the configuration in force chooses.
    fn put_tema_in_force(&mut self) -> Result<bool, Vec<FileError>> {
        let chosen = chosen(&self.shell.theme);
        self.file = file(&self.dir, chosen);
        // claro ou escuro is the chosen file's to say, also when its CSS has an error and the
        // Tema in force stays: Koema Comp, which cannot read CSS, goes by the file too, through the
        // same function, so a `shell.toml` with an error in `theme` is read the same by all
        let scheme = koema_config::shell::chosen_color_scheme(&self.dir);
        let scheme_changed = std::mem::replace(&mut self.scheme, scheme) != scheme;
        let Tema {
            css,
            blurs,
            start_symbol,
            ..
        } = read_in(
            &self.dir,
            chosen,
            &self.appearance.accessibility,
            &self.appearance.motion,
        )?;
        if css == self.css && blurs == self.blurs && start_symbol == self.start_symbol && !scheme_changed {
            return Ok(false);
        }
        self.css = css;
        self.blurs = blurs;
        self.start_symbol = start_symbol;
        Ok(true)
    }
}

/// The Tema `shell.toml`'s `theme` chooses: none chosen is the first built-in, Koema Escuro.
pub fn chosen(theme: &str) -> &str {
    match theme {
        "" => BUILTIN[0].0,
        chosen => chosen,
    }
}

/// A Tema as read, whether in force or not.
#[derive(Clone, Debug, PartialEq)]
pub struct Tema {
    /// As it goes to GTK, without the `-koema-` declarations.
    pub css: String,
    /// What the `-koema-` declarations say, by element.
    pub blurs: HashMap<String, Blur>,
    pub start_symbol: StartSymbol,
    /// Claro ou escuro, by `-koema-color-scheme`: dark for a Tema that says nothing.
    pub scheme: ColorScheme,
}

/// The Tema `chosen`, a built-in's name or a CSS file's path in `dir`'s `themes/`, read and
/// checked as the shell puts a Tema in force, without putting it in force.
pub fn read(dir: &Path, chosen: &str) -> Result<Tema, Vec<FileError>> {
    let builtin = BUILTIN.iter().find(|(name, _, _)| *name == chosen);
    let (file, css) = match (builtin, file(dir, chosen)) {
        (Some((name, css, _)), _) => (PathBuf::from(name), css.to_string()),
        (None, file) => {
            let file = file.expect("a Tema that is not built in is a file");
            let css = koema_config::read_text(&file).map_err(|error| vec![error])?;
            let css = css.ok_or_else(|| {
                vec![FileError {
                    file: file.clone(),
                    line: None,
                    reason: gettextrs::gettext("o arquivo não existe"),
                }]
            })?;
            (file, css)
        }
    };
    let scheme = declared_scheme(&css).unwrap_or_default();
    // out before GTK's check, which takes them for errors
    let (css, blurs, symbol, mut errors) = extract(&file, &css);
    errors.extend(css_errors(&file, &css));
    if !errors.is_empty() {
        errors.sort_by_key(|error| error.line);
        return Err(errors);
    }
    let start_symbol = match (symbol, builtin) {
        // an absolute path replaces the folder
        (Some(symbol), _) => StartSymbol::File(file.parent().unwrap_or(Path::new("")).join(symbol)),
        (None, Some((_, _, svg))) => StartSymbol::Builtin(svg),
        (None, None) => StartSymbol::Builtin(BUILTIN[0].2),
    };
    Ok(Tema {
        css,
        blurs,
        start_symbol,
        scheme,
    })
}

/// [`read`] as Acessibilidade has it: a built-in Tema in alto contraste has the variant's colours
/// and no Desfoque or Vidro Líquido; the text of any Tema grows with the text scale. A Tema that
/// is a file of the user's is theirs to make legible, and only its text grows.
pub fn read_with(dir: &Path, chosen: &str, accessibility: &Accessibility) -> Result<Tema, Vec<FileError>> {
    read_in(dir, chosen, accessibility, &Motion::default())
}

/// [`read_with`] at the speed of the animations: the times of the transitions and animations of
/// any Tema, built-in or the user's, are divided by it.
pub fn read_in(
    dir: &Path,
    chosen: &str,
    accessibility: &Accessibility,
    motion: &Motion,
) -> Result<Tema, Vec<FileError>> {
    let mut tema = read(dir, chosen)?;
    let builtin = BUILTIN.iter().any(|(name, _, _)| *name == chosen);
    if accessibility.high_contrast && builtin {
        tema.css = crate::accessibility::high_contrast(&tema.css, tema.scheme);
        tema.blurs.clear();
    }
    tema.css = crate::accessibility::scale_text(&tema.css, accessibility.text_scale);
    tema.css = crate::accessibility::scale_motion(&tema.css, motion.speed);
    Ok(tema)
}

/// The file of the Tema `chosen`, `None` for a built-in.
fn file(dir: &Path, chosen: &str) -> Option<PathBuf> {
    koema_config::shell::theme_file(dir, chosen)
}

/// The Temas there are to choose: the built-ins, then the CSS files right in `dir`'s `themes/`,
/// by name.
pub fn list(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir.join(THEMES_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".css"))
        .collect();
    files.sort();
    BUILTIN
        .iter()
        .map(|(name, _, _)| name.to_string())
        .chain(files)
        .collect()
}

/// `css` with each selector of its top-level rules put inside `scope`: what a Tema says reaches
/// only the widgets under one with that class, as a sample of it among other widgets. At-rules
/// are kept as they are, with what they hold.
// shortcut: the rules inside @media are not scoped; scope them if a Tema ever uses one
pub fn scoped(css: &str, scope: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::new();
    // up to where `css` is in `out`
    let mut copied = 0;
    let mut depth = 0;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = after_comment(css, i);
                continue;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'{' => {
                let prelude = &css[start..i];
                let selectors = without_comments(prelude);
                if depth == 0 && !selectors.trim().is_empty() && !selectors.trim_start().starts_with('@') {
                    let leading = &prelude[..prelude.len() - prelude.trim_start().len()];
                    out.push_str(&css[copied..start]);
                    out.push_str(leading);
                    out.push_str(&scope_each(&selectors, scope));
                    out.push(' ');
                    copied = i;
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                start = i + 1;
            }
            b';' if depth == 0 => start = i + 1,
            _ => {}
        }
        i += 1;
    }
    out + &css[copied..]
}

/// Each selector of the list `selectors`, by its commas outside parentheses, inside `scope`.
fn scope_each(selectors: &str, scope: &str) -> String {
    let mut each = Vec::new();
    let (mut parens, mut from) = (0, 0);
    for (at, c) in selectors.char_indices() {
        match c {
            '(' => parens += 1,
            ')' => parens -= 1,
            ',' if parens == 0 => {
                each.push(&selectors[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    each.push(&selectors[from..]);
    each.iter()
        .map(|selector| format!("{scope} {}", selector.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Takes the `-koema-` declarations out of `css`: the text for GTK, each declaration blanked in
/// place so that GTK's lines are still the file's, what they declare by element, the start
/// symbol's path as written, and their errors.
fn extract(file: &Path, css: &str) -> (String, HashMap<String, Blur>, Option<String>, Vec<FileError>) {
    let bytes = css.as_bytes();
    let mut blanks = Vec::new();
    let mut declared = HashMap::new();
    let mut symbol = None;
    let mut errors = Vec::new();
    let mut depth = 0;
    // where the selector or declaration being read starts
    let mut start = 0;
    // of the block at depth 1
    let mut selector = String::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = after_comment(css, i);
                continue;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'{' => {
                if depth == 0 {
                    selector = without_comments(&css[start..i]).trim().to_owned();
                }
                depth += 1;
                start = i + 1;
            }
            b';' | b'}' if depth > 0 => {
                let name = skip_comments(css, start).min(i);
                if css[name..i].starts_with("-koema-") {
                    blanks.push(name..if bytes[i] == b';' { i + 1 } else { i });
                    let declaration = without_comments(&css[name..i]);
                    let (property, value) = declaration.split_once(':').unwrap_or((&declaration, ""));
                    let (property, value) = (property.trim(), value.trim());
                    let declared = match (depth, elements(&selector)) {
                        // what it says is read by `declared_scheme`, which Koema Comp uses too
                        (1, _) if property == COLOR_SCHEME_PROPERTY => {
                            ColorScheme::parse(value).map(|_| ()).ok_or_else(|| {
                                format!(
                                    "{} {value}",
                                    gettext("o claro ou escuro de um Tema é light ou dark:")
                                )
                            })
                        }
                        (1, _) if property == START_SYMBOL && selector == ".taskbar-start-button" => {
                            url(value)
                                .map(|path| symbol = Some(path.to_owned()))
                                .ok_or_else(|| {
                                    format!(
                                        "{} {value}",
                                        gettext("o símbolo do botão Iniciar é um url(\"arquivo\"):")
                                    )
                                })
                        }
                        (_, _) if property == START_SYMBOL => Err(format!(
                            "{} {selector}",
                            gettext("-koema-start-symbol só vale no seletor .taskbar-start-button:")
                        )),
                        (1, Some(elements)) => declare(&mut declared, &elements, property, value),
                        (1, None) => Err(format!(
                            "{} {selector}",
                            gettext("propriedade -koema- num seletor que não é um elemento do Koema Shell:")
                        )),
                        _ => Err(format!(
                            "{} {property}",
                            gettext("propriedade -koema- dentro de um bloco aninhado:")
                        )),
                    };
                    if let Err(reason) = declared {
                        errors.push(FileError {
                            file: file.to_owned(),
                            line: Some(css[..name].matches('\n').count() + 1),
                            reason,
                        });
                    }
                }
                if bytes[i] == b'}' {
                    depth -= 1;
                }
                start = i + 1;
            }
            b';' => start = i + 1,
            _ => {}
        }
        i += 1;
    }
    // blanked char by char, newlines kept
    let mut blanks = blanks.into_iter().peekable();
    let css = css
        .char_indices()
        .map(|(at, c)| {
            while blanks.next_if(|blank| blank.end <= at).is_some() {}
            match blanks.peek() {
                Some(blank) if blank.contains(&at) && c != '\n' => ' ',
                _ => c,
            }
        })
        .collect();
    let blurs = (declared.into_iter())
        .map(|(element, declared)| (element, declared.blur()))
        .collect();
    (css, blurs, symbol, errors)
}

/// The path in `url("…")`, quoted or not.
fn url(value: &str) -> Option<&str> {
    let inside = value.strip_prefix("url(")?.strip_suffix(')')?.trim();
    let unquoted = ['"', '\'']
        .iter()
        .find_map(|q| inside.strip_prefix(*q)?.strip_suffix(*q));
    Some(unquoted.unwrap_or(inside)).filter(|path| !path.is_empty())
}

/// The elements of [`ELEMENTS`] a selector names, each by its class alone: `.taskbar`, or a
/// list of those.
fn elements(selector: &str) -> Option<Vec<&'static str>> {
    selector
        .split(',')
        .map(|one| {
            let class = one.trim().strip_prefix('.')?;
            ELEMENTS.into_iter().find(|element| *element == class)
        })
        .collect()
}

/// An element's `-koema-` declarations as read so far, before the defaults that depend on the
/// glass.
#[derive(Default)]
struct Declared {
    strength: Option<f64>,
    corner_radius: u32,
    glass: bool,
    parts: Glass,
    tone: Tone,
}

impl Declared {
    fn blur(&self) -> Blur {
        let unset = if self.glass { GLASS_BLUR_STRENGTH } else { 0.0 };
        Blur {
            strength: self.strength.unwrap_or(unset),
            corner_radius: self.corner_radius,
            glass: self.glass.then_some(self.parts),
            tone: self.tone,
        }
    }
}

fn declare(
    declared: &mut HashMap<String, Declared>,
    elements: &[&str],
    property: &str,
    value: &str,
) -> Result<(), String> {
    let invalid = |reason: &str| format!("{} {value}", gettext(reason));
    let fraction = |reason| {
        (value.parse::<f64>().ok())
            .filter(|fraction| (0.0..=1.0).contains(fraction))
            .ok_or_else(|| invalid(reason))
    };
    let px = |reason| {
        (value.strip_suffix("px").or((value == "0").then_some(value)))
            .and_then(|px| px.parse::<u32>().ok())
            .ok_or_else(|| invalid(reason))
    };
    let intensity = || fraction(noop("a intensidade do Vidro Líquido é um número de 0 a 1:"));
    let length = || {
        px(noop(
            "a medida do Vidro Líquido é um número inteiro de px, como 12px:",
        ))
    };
    let color = || {
        // GDK's own CSS colour parser, which needs no display; a @define-color name is not known here
        let rgba = gtk::gdk::RGBA::parse(value).map_err(|_| {
            invalid(noop(
                "a cor do Vidro Líquido é uma cor do CSS, como rgba(255, 255, 255, 0.6), sem @define-color:",
            ))
        })?;
        let byte = |channel: f32| (channel * 255.0).round() as u32;
        Ok::<_, String>(
            byte(rgba.red()) << 24 | byte(rgba.green()) << 16 | byte(rgba.blue()) << 8 | byte(rgba.alpha()),
        )
    };
    let change: Box<dyn Fn(&mut Declared)> = match property {
        "-koema-blur-strength" => {
            let strength = fraction(noop("a força do Desfoque é um número de 0 a 1:"))?;
            Box::new(move |d| d.strength = Some(strength))
        }
        "-koema-blur-corner-radius" => {
            let radius = px(noop("o raio dos cantos é um número inteiro de px, como 12px:"))?;
            Box::new(move |d| d.corner_radius = radius)
        }
        "-koema-blur-luminance" => {
            let luminance = fraction(noop("o alvo de luminosidade do Desfoque é um número de 0 a 1:"))?;
            Box::new(move |d| d.tone.luminance = luminance)
        }
        "-koema-blur-luminance-strength" => {
            let strength = fraction(noop("a força da luminosidade do Desfoque é um número de 0 a 1:"))?;
            Box::new(move |d| d.tone.strength = strength)
        }
        "-koema-blur-saturation" => {
            let saturation = (value.parse::<f64>().ok())
                .filter(|saturation| (0.0..=Tone::MAX_SATURATION).contains(saturation))
                .ok_or_else(|| invalid(noop("a saturação do Desfoque é um número de 0 a 2:")))?;
            Box::new(move |d| d.tone.saturation = saturation)
        }
        "-koema-glass" => {
            let on = match value {
                "on" => true,
                "off" => false,
                _ => return Err(invalid(noop("-koema-glass é on ou off:"))),
            };
            Box::new(move |d| d.glass = on)
        }
        "-koema-glass-refraction" => {
            let refraction = intensity()?;
            Box::new(move |d| d.parts.refraction = refraction)
        }
        "-koema-glass-refraction-width" => {
            let width = length()?;
            Box::new(move |d| d.parts.refraction_width = width)
        }
        "-koema-glass-rim" => {
            let rim = intensity()?;
            Box::new(move |d| d.parts.rim = rim)
        }
        "-koema-glass-rim-width" => {
            let width = length()?;
            Box::new(move |d| d.parts.rim_width = width)
        }
        "-koema-glass-rim-color" => {
            let color = color()?;
            Box::new(move |d| d.parts.rim_color = color)
        }
        "-koema-glass-shadow" => {
            let shadow = intensity()?;
            Box::new(move |d| d.parts.shadow = shadow)
        }
        "-koema-glass-shadow-color" => {
            let color = color()?;
            Box::new(move |d| d.parts.shadow_color = color)
        }
        "-koema-glass-shadow-size" => {
            let size = length()?;
            Box::new(move |d| d.parts.shadow_size = size)
        }
        _ => {
            return Err(format!(
                "{} {property}",
                gettext("propriedade -koema- desconhecida:")
            ));
        }
    };
    for element in elements {
        change(declared.entry(element.to_string()).or_default());
    }
    Ok(())
}

/// Past the comment that starts at `at`; the end of the text when it is not closed.
fn after_comment(css: &str, at: usize) -> usize {
    css[at + 2..].find("*/").map_or(css.len(), |end| at + 2 + end + 2)
}

/// Where the text from `at` starts, past blanks and comments.
fn skip_comments(css: &str, mut at: usize) -> usize {
    loop {
        at = css.len() - css[at..].trim_start().len();
        if !css[at..].starts_with("/*") {
            return at;
        }
        at = after_comment(css, at);
    }
}

fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some(open) = text[at..].find("/*").map(|open| at + open) {
        out.push_str(&text[at..open]);
        at = after_comment(text, open);
    }
    out + &text[at..]
}

/// GTK's CSS parser is not thread-safe, and the tests reach it from their own threads.
static GTK_CSS: Mutex<()> = Mutex::new(());

/// What GTK's parser finds wrong in `css`. GTK applies the rest of a CSS with errors, so the
/// text is checked here, in a provider of its own, before it goes to the one in force.
/// Warnings (a deprecated property, a missing `;` before `}`) do not count: GTK applies the
/// rule anyway.
fn css_errors(file: &Path, css: &str) -> Vec<FileError> {
    let _gtk = GTK_CSS.lock().unwrap_or_else(PoisonError::into_inner);
    // not `CssProvider::new()`, which wants GTK initialised on a display: parsing needs none
    let provider: gtk::CssProvider =
        unsafe { gtk::CssProvider::from_glib_full(gtk::ffi::gtk_css_provider_new()) };
    let errors = Rc::new(RefCell::new(Vec::new()));
    provider.connect_parsing_error(glib::clone!(
        #[strong]
        errors,
        #[to_owned]
        file,
        move |_, section, error| {
            if error.kind::<gtk::CssParserWarning>().is_none() {
                errors.borrow_mut().push(FileError {
                    file: file.clone(),
                    line: Some(section.start_location().lines() + 1),
                    reason: error.message().to_owned(),
                });
            }
        }
    ));
    provider.load_from_string(css);
    errors.take()
}
