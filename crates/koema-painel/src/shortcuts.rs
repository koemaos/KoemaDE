//! The Atalhos page: Koema Comp's shortcuts, `[shortcuts]` of `koema-comp.toml`, in groups, each
//! changed with the shortcut recorder; the terminal and the browser they open; the tap of Super;
//! and the user's shortcuts that run a command.
//!
//! The file writes the run mode's own modifier as `Mod`. The page shows it as the mode reads
//! it, which Koema Comp's canal de consultas tells ([`session`]): Alt in the window mode, Super in
//! the real session. Outside Koema Comp there is no mode: the page shows `Mod` as the file writes
//! it and checks clashes for the real session, the one the file is for.

use std::path::Path;

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_config::{
    FileError, Model,
    koema_comp::KoemaComp,
    noop,
    shortcuts::{Action, Bound, Custom, Keys, Modifier, Shortcuts},
    toml_edit::{Item, value},
};

use crate::{App, Control, Dimmed, File, Page, Setting, key_state};

pub const ID: &str = "shortcuts";
const ICON: &str = "preferences-desktop-keyboard-shortcuts-symbolic";

/// A change to `koema-comp.toml`: a key of `[shortcuts]` and its value, `None` for its default.
pub type Change = ([&'static str; 2], Option<Item>);

/// Each action's key, in [`Action::ALL`]'s order.
static PATHS: [[&str; 2]; Action::ALL.len()] = paths();

const fn paths() -> [[&'static str; 2]; Action::ALL.len()] {
    let mut paths = [["shortcuts", ""]; Action::ALL.len()];
    let mut i = 0;
    while i < paths.len() {
        paths[i][1] = Action::ALL[i].name();
        i += 1;
    }
    paths
}

fn path(action: Action) -> [&'static str; 2] {
    ["shortcuts", action.name()]
}

/// The groups of the page, in its order: the actions of each, then the cards that close it.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    Apps,
    Windows,
    Workspaces,
    Tiling,
    TilingFocus,
    TilingSize,
    TilingStacks,
    SoundBrightnessAndMedia,
    Screenshots,
    KeyboardAndSession,
}

/// An action's group and its name, in pt-BR, untranslated.
fn about(action: Action) -> (Group, &'static str) {
    use Action::*;
    match action {
        OpenTerminal => (Group::Apps, noop("Abrir o terminal")),
        OpenBrowser => (Group::Apps, noop("Abrir o navegador")),
        StartMenu => (Group::Apps, noop("Abrir o Menu Iniciar")),
        FocusTaskbar => (Group::Apps, noop("Levar o teclado à Barra de Tarefas")),
        FocusIsland => (Group::Apps, noop("Levar o teclado à Ilha")),
        CloseWindow => (Group::Windows, noop("Fechar a janela")),
        MaximizeWindow => (Group::Windows, noop("Maximizar a janela")),
        RestoreWindow => (Group::Windows, noop("Restaurar a janela")),
        UnminimizeWindow => (Group::Windows, noop("Trazer de volta a janela minimizada")),
        ToggleKeptOnTop => (Group::Windows, noop("Manter a janela por cima")),
        ShowDesktop => (Group::Windows, noop("Mostrar a área de trabalho")),
        SwitchWindows => (Group::Windows, noop("Alternar entre as janelas")),
        WindowToLeftMonitor => (Group::Windows, noop("Janela para o monitor da esquerda")),
        WindowToRightMonitor => (Group::Windows, noop("Janela para o monitor da direita")),
        NewWorkspace => (Group::Workspaces, noop("Nova Área de Trabalho")),
        PreviousWorkspace => (Group::Workspaces, noop("Área de Trabalho anterior")),
        NextWorkspace => (Group::Workspaces, noop("Área de Trabalho seguinte")),
        MoveWindowToPreviousWorkspace => (Group::Workspaces, noop("Mover a janela para a Área anterior")),
        MoveWindowToNextWorkspace => (Group::Workspaces, noop("Mover a janela para a Área seguinte")),
        SendWindowToPreviousWorkspace => (Group::Workspaces, noop("Enviar a janela à Área anterior")),
        SendWindowToNextWorkspace => (Group::Workspaces, noop("Enviar a janela à Área seguinte")),
        RemoveWorkspace => (Group::Workspaces, noop("Remover a Área de Trabalho")),
        ToggleTiling => (Group::Tiling, noop("Ligar ou desligar o Tiling")),
        FocusLeft => (Group::TilingFocus, noop("Foco à esquerda")),
        FocusDown => (Group::TilingFocus, noop("Foco abaixo")),
        FocusUp => (Group::TilingFocus, noop("Foco acima")),
        FocusRight => (Group::TilingFocus, noop("Foco à direita")),
        MoveWindowLeft => (Group::TilingFocus, noop("Mover a janela para a esquerda")),
        MoveWindowDown => (Group::TilingFocus, noop("Mover a janela para baixo")),
        MoveWindowUp => (Group::TilingFocus, noop("Mover a janela para cima")),
        MoveWindowRight => (Group::TilingFocus, noop("Mover a janela para a direita")),
        GrowHorizontally => (Group::TilingSize, noop("Aumentar na horizontal")),
        ShrinkHorizontally => (Group::TilingSize, noop("Diminuir na horizontal")),
        GrowVertically => (Group::TilingSize, noop("Aumentar na vertical")),
        ShrinkVertically => (Group::TilingSize, noop("Diminuir na vertical")),
        NextTilingLayout => (Group::Tiling, noop("Próximo layout")),
        PreviousTilingLayout => (Group::Tiling, noop("Layout anterior")),
        ToggleFloating => (Group::Tiling, noop("Alternar flutuante")),
        ToggleMonocle => (Group::Tiling, noop("Monóculo")),
        StackLeft => (Group::TilingStacks, noop("Empilhar com a da esquerda")),
        StackDown => (Group::TilingStacks, noop("Empilhar com a de baixo")),
        StackUp => (Group::TilingStacks, noop("Empilhar com a de cima")),
        StackRight => (Group::TilingStacks, noop("Empilhar com a da direita")),
        Unstack => (Group::TilingStacks, noop("Desempilhar")),
        UnstackAll => (Group::TilingStacks, noop("Desfazer todas as pilhas")),
        StackAll => (Group::TilingStacks, noop("Empilhar todas")),
        StackNext => (Group::TilingStacks, noop("Próxima janela da pilha")),
        StackPrevious => (Group::TilingStacks, noop("Janela anterior da pilha")),
        StackMoveNext => (Group::TilingStacks, noop("Levar adiante na pilha")),
        StackMovePrevious => (Group::TilingStacks, noop("Levar para trás na pilha")),
        ToggleStackNewWindows => (Group::TilingStacks, noop("Empilhar as janelas novas")),
        VolumeUp => (Group::SoundBrightnessAndMedia, noop("Aumentar o volume")),
        VolumeDown => (Group::SoundBrightnessAndMedia, noop("Diminuir o volume")),
        VolumeMute => (Group::SoundBrightnessAndMedia, noop("Silenciar o som")),
        MicrophoneMute => (Group::SoundBrightnessAndMedia, noop("Silenciar o microfone")),
        BrightnessUp => (Group::SoundBrightnessAndMedia, noop("Aumentar o brilho")),
        BrightnessDown => (Group::SoundBrightnessAndMedia, noop("Diminuir o brilho")),
        MediaPlayPause => (Group::SoundBrightnessAndMedia, noop("Tocar ou pausar a mídia")),
        MediaNext => (Group::SoundBrightnessAndMedia, noop("Próxima faixa")),
        MediaPrevious => (Group::SoundBrightnessAndMedia, noop("Faixa anterior")),
        MediaStop => (Group::SoundBrightnessAndMedia, noop("Parar a mídia")),
        Screenshot => (Group::Screenshots, noop("Abrir a barra de captura")),
        ScreenshotArea => (Group::Screenshots, noop("Capturar uma área da tela")),
        ScreenshotWindow => (Group::Screenshots, noop("Capturar a janela ativa")),
        RecordScreen => (Group::Screenshots, noop("Gravar a tela")),
        RecordArea => (Group::Screenshots, noop("Gravar uma área da tela")),
        ShowShortcuts => (Group::KeyboardAndSession, noop("Abrir a lista de atalhos")),
        SwitchLayout => (Group::KeyboardAndSession, noop("Trocar o layout do teclado")),
        ToggleScreenReader => (
            Group::KeyboardAndSession,
            noop("Ligar ou desligar o leitor de tela"),
        ),
        Lock => (Group::KeyboardAndSession, noop("Bloquear a sessão")),
        Quit => (Group::KeyboardAndSession, noop("Encerrar a sessão")),
    }
}

/// The icon of a group's lines, the subject's, where the action has none of its own.
fn group_icon(group: Group) -> &'static str {
    match group {
        Group::Apps => "view-app-grid-symbolic",
        Group::Windows => "focus-windows-symbolic",
        Group::Workspaces => "view-grid-symbolic",
        Group::Tiling => "view-dual-symbolic",
        Group::TilingFocus => "go-jump-symbolic",
        Group::TilingSize => "zoom-fit-best-symbolic",
        Group::TilingStacks => "view-paged-symbolic",
        Group::SoundBrightnessAndMedia => "audio-volume-high-symbolic",
        Group::Screenshots => "camera-photo-symbolic",
        Group::KeyboardAndSession => ICON,
    }
}

/// An action's icon: its group's, or its own where what it does has a well known one.
fn icon(action: Action) -> &'static str {
    use Action::*;
    match action {
        OpenTerminal => "utilities-terminal-symbolic",
        OpenBrowser => "web-browser-symbolic",
        CloseWindow => "window-close-symbolic",
        MaximizeWindow => "window-maximize-symbolic",
        RestoreWindow => "window-restore-symbolic",
        UnminimizeWindow => "window-minimize-symbolic",
        ToggleKeptOnTop => "view-pin-symbolic",
        VolumeDown => "audio-volume-low-symbolic",
        VolumeMute => "audio-volume-muted-symbolic",
        MicrophoneMute => "microphone-sensitivity-muted-symbolic",
        BrightnessUp | BrightnessDown => "display-brightness-symbolic",
        MediaPlayPause => "media-playback-start-symbolic",
        MediaNext => "media-skip-forward-symbolic",
        MediaPrevious => "media-skip-backward-symbolic",
        MediaStop => "media-playback-stop-symbolic",
        Lock => "system-lock-screen-symbolic",
        Quit => "system-log-out-symbolic",
        ToggleScreenReader => "preferences-desktop-accessibility-symbolic",
        _ => group_icon(about(action).0),
    }
}

fn group_title(group: Group) -> String {
    match group {
        Group::Apps => gettext("Aplicativos"),
        Group::Windows => gettext("Janelas"),
        Group::Workspaces => gettext("Áreas de Trabalho"),
        Group::Tiling => gettext("Tiling"),
        Group::TilingFocus => gettext("Foco e posição no Tiling"),
        Group::TilingSize => gettext("Tamanho no Tiling"),
        Group::TilingStacks => gettext("Pilhas"),
        Group::SoundBrightnessAndMedia => gettext("Som, brilho e mídia"),
        Group::Screenshots => gettext("Captura de tela"),
        Group::KeyboardAndSession => gettext("Teclado e sessão"),
    }
}

/// The apps the terminal shortcut may open. The browser is the Aplicativos padrão page's choice.
pub struct Programs {
    pub terminals: Vec<App>,
}

impl Programs {
    /// The installed terminals (the apps of the `TerminalEmulator` category).
    pub fn installed() -> Self {
        Self::among(&gio::AppInfo::all())
    }

    /// The terminals among `installed`.
    pub fn among(installed: &[gio::AppInfo]) -> Self {
        let ids = |infos: &mut dyn Iterator<Item = &gio::AppInfo>| -> Vec<String> {
            infos
                .filter(|info| info.should_show())
                .filter_map(|info| info.id().map(String::from))
                .collect()
        };
        let terminals = ids(&mut installed
            .iter()
            .filter(|info| koema_shell::pinned::is_terminal(info)));
        Self {
            terminals: crate::apps(&terminals, installed),
        }
    }
}

/// The run mode's modifier, as Koema Comp's canal de consultas tells it; `None` outside Koema Comp.
pub fn session() -> Option<Modifier> {
    ask_session(Path::new(&koema_config::compositor_socket()?))
}

/// The `session` query on the canal de consultas at `socket` (`docs/canal-de-consultas.md`).
pub fn ask_session(socket: &Path) -> Option<Modifier> {
    Modifier::named(crate::query::ask_at(socket, "session")?["modifier"].as_str()?)
}

fn in_force_over(session: Option<Modifier>) -> KoemaComp {
    let mut in_force = KoemaComp::default();
    // outside Koema Comp, the file's own session
    in_force.shortcuts.modifier = session.unwrap_or(Modifier::Super);
    in_force
}

/// The shortcuts of `dir`'s file as Koema Comp reads them in the run mode `session`.
pub fn in_force(dir: &Path, session: Option<Modifier>) -> Shortcuts {
    koema_config::load(dir, &in_force_over(session)).config.shortcuts
}

/// `keys` as the run mode `session` reads them: `Mod` outside Koema Comp.
fn shown(keys: Option<Keys>, session: Option<Modifier>) -> String {
    match (keys, session) {
        (None, _) => gettext("Nenhum"),
        (Some(keys), Some(mode)) => keys.resolved(mode).to_string(),
        (Some(keys), None) => keys.to_string(),
    }
}

pub fn page(dir: &Path) -> Page {
    page_for(dir, session(), &Programs::installed())
}

/// [`page`], with what Koema Comp answered and the apps installed, asked once for every page.
pub fn page_among(dir: &Path, running: Option<&crate::query::Running>, installed: &[gio::AppInfo]) -> Page {
    page_for(dir, running.and_then(|r| r.modifier), &Programs::among(installed))
}

/// The page for the run mode `session` and the `programs` installed.
pub fn page_for(dir: &Path, session: Option<Modifier>, programs: &Programs) -> Page {
    let file = File::read_over(dir, &in_force_over(session));
    let config = &file.loaded.config.shortcuts;
    let mode = config.modifier;
    let note = match session {
        Some(Modifier::Alt) => gettext(
            "No modo janela os atalhos usam Alt onde a sessão real usa Super, para não brigarem \
             com os da sessão por fora. O arquivo guarda Mod, que vale pelos dois.",
        ),
        Some(Modifier::Super) => gettext("Mod, no arquivo, é a tecla Super."),
        None => gettext(
            "Fora do Koema Comp: as combinações aparecem como o arquivo as guarda, com Mod, que é \
             Super na sessão real e Alt no modo janela. Os conflitos são conferidos para a sessão \
             real.",
        ),
    };
    let (_, dimmed) = key_state(&file.document, &file.path, &["shortcuts"]);
    let mut reset_all = Setting {
        file: KoemaComp::FILE,
        path: &["shortcuts"],
        icon: ICON,
        name: gettext("Todos os atalhos"),
        description: note,
        // the file's keys, even those in a clash, which the model in force leaves out
        control: Control::ResetShortcuts {
            changed: PATHS
                .iter()
                .any(|path| key_state(&file.document, &file.path, path).0),
            mode,
        },
        value: Item::None,
        default: Item::None,
        // the card's own reset is the button
        written: false,
        dimmed,
        error: None,
        section: None,
        hidden: false,
    };
    let mut settings = Vec::new();
    for group in [
        Group::Apps,
        Group::Windows,
        Group::Workspaces,
        Group::Tiling,
        Group::TilingFocus,
        Group::TilingSize,
        Group::TilingStacks,
        Group::SoundBrightnessAndMedia,
        Group::Screenshots,
        Group::KeyboardAndSession,
    ] {
        let start = settings.len();
        for (i, &action) in Action::ALL.iter().enumerate() {
            let (of, name) = about(action);
            if of != group {
                continue;
            }
            settings.push(file.setting(
                &PATHS[i],
                icon(action),
                gettext(name),
                gettext(action.description()),
                Control::Keys {
                    action,
                    shown: shown(config.keys(action), session),
                    mode,
                    removable: action != Action::Quit,
                },
            ));
        }
        if group == Group::Apps {
            settings.extend(programs_and_tap(&file, session, programs));
        }
        settings[start].section = Some(group_title(group));
    }
    let mut custom = file.setting(
        &["shortcuts", "custom"],
        "system-run-symbolic",
        gettext("Seus atalhos"),
        gettext("Combinações que abrem um programa seu, sem passar pelo Menu Iniciar."),
        Control::Commands {
            rows: (config.custom.iter())
                .map(|custom| (shown(Some(custom.keys), session), command_text(&custom.command)))
                .collect(),
            mode,
        },
    );
    if let Some(why) = custom_in_error(&file) {
        custom
            .dimmed
            .get_or_insert(crate::list_in_error(&file.path, &why));
    }
    custom.section = Some(gettext("Atalhos que rodam um comando"));
    settings.push(custom);
    // last: a button that undoes everything is not what a page of shortcuts opens with
    reset_all.section = Some(gettext("Voltar ao padrão"));
    settings.push(reset_all);
    Page {
        id: ID,
        group: gettext("Janelas"),
        icon: ICON,
        name: gettext("Atalhos"),
        about: gettext(
            "As combinações de teclas que fazem as coisas acontecerem. Para trocar uma, aperte a nova.",
        ),
        settings,
        preview: None,
        tiling: None,
    }
}

/// The terminal the shortcut opens (the Aplicativos padrão page's too), and the tap of Super.
fn programs_and_tap(file: &File<KoemaComp>, session: Option<Modifier>, programs: &Programs) -> [Setting; 2] {
    let shortcuts = &file.loaded.config.shortcuts;
    let choices = |default: String, installed: &[App], chosen: &str| {
        let mut apps = vec![App {
            id: String::new(),
            name: default,
            icon: None,
        }];
        let mut by_name = installed.to_vec();
        by_name.sort_by_cached_key(|app| (koema_config::fold(&app.name), app.id.clone()));
        apps.extend(by_name);
        if !apps.iter().any(|app| app.id == chosen) {
            apps.push(App {
                id: chosen.to_owned(),
                name: chosen.to_owned(),
                icon: None,
            });
        }
        apps
    };
    let mut tap = file.setting(
        &["shortcuts", "super_tap"],
        "view-app-grid-symbolic",
        gettext("Toque de Super"),
        gettext("Apertar e soltar Super sozinho abre o Menu Iniciar."),
        Control::Switch,
    );
    if session == Some(Modifier::Alt) {
        tap.dimmed.get_or_insert(Dimmed {
            why: gettext(
                "Vale só na sessão real: no modo janela, Super é da sessão por fora, e o Menu \
                 Iniciar abre pelo atalho dele.",
            ),
            leads_to: Some(crate::Lead::Setting {
                page: ID,
                path: &["shortcuts", "start_menu"],
            }),
        });
    }
    [
        file.setting(
            &["shortcuts", "terminal"],
            "utilities-terminal-symbolic",
            gettext("Terminal dos atalhos"),
            gettext(
                "O terminal que o atalho de abrir o terminal abre; é o mesmo da página Aplicativos padrão.",
            ),
            Control::Program(choices(
                gettext("Padrão: $TERMINAL, foot ou outro"),
                &programs.terminals,
                &shortcuts.terminal,
            )),
        ),
        tap,
    ]
}

/// What the recorder sets: an action's combination, or a user's shortcut (`index` `None` for a
/// new one) with its command.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Action(Action),
    Custom {
        index: Option<usize>,
        command: Vec<String>,
    },
}

/// What a combination recorded for a [`Target`] does to the file.
#[derive(Debug)]
pub enum Recorded {
    /// Nobody else has it: write these, in one step.
    Write(Vec<Change>),
    /// It is `other`'s, named for the user. `replace` takes it from there and writes it, or
    /// says why it cannot be taken: quitting the session never goes without a shortcut, and a
    /// user's shortcut is never deleted by another.
    Clash {
        other: String,
        replace: Result<Vec<Change>, String>,
    },
}

/// What recording `keys` (as the file writes them) for `target` does, with `shortcuts` the ones
/// in force in the run mode: clashes are checked as Koema Comp matches keys in that mode.
pub fn record(shortcuts: &Shortcuts, target: &Target, keys: Keys) -> Recorded {
    let mode = shortcuts.modifier;
    let own = match target {
        Target::Action(action) => Some(Bound::Action(*action)),
        Target::Custom { index, .. } => index.map(Bound::Custom),
    };
    let write = match target {
        Target::Action(action) => {
            let default = action.default_keys(mode).map(|keys| keys.resolved(mode));
            let item = (default != Some(keys.resolved(mode))).then(|| value(keys.to_string()));
            (path(*action), item)
        }
        Target::Custom { index, command } => {
            let mut custom = shortcuts.custom.clone();
            let new = Custom {
                keys,
                command: command.clone(),
            };
            match index.and_then(|i| custom.get_mut(i)) {
                Some(old) => *old = new,
                None => custom.push(new),
            }
            custom_change(shortcuts, custom)
        }
    };
    let pressed = keys.resolved(mode);
    let other = shortcuts
        .bound()
        .find(|&(k, bound)| k == pressed && Some(bound) != own);
    match other {
        None => Recorded::Write(vec![write]),
        Some((_, Bound::Action(Action::Quit))) => Recorded::Clash {
            other: gettext(about(Action::Quit).1),
            replace: Err(gettext("Encerrar a sessão não pode ficar sem atalho.")),
        },
        Some((_, Bound::Action(action))) => Recorded::Clash {
            other: gettext(about(action).1),
            replace: Ok(vec![(path(action), Some(value(""))), write]),
        },
        Some((_, Bound::Custom(i))) => {
            let command = command_text(&shortcuts.custom[i].command);
            Recorded::Clash {
                other: format!("{} {command}", gettext("o atalho que roda")),
                replace: Err(gettext(
                    "Mude ou apague antes aquele atalho, na lista dos que rodam um comando.",
                )),
            }
        }
    }
}

fn custom_change(shortcuts: &Shortcuts, custom: Vec<Custom>) -> Change {
    let item = (!custom.is_empty()).then(|| {
        Shortcuts {
            custom,
            ..shortcuts.clone()
        }
        .custom_item()
    });
    (["shortcuts", "custom"], item)
}

/// Deletes the user's shortcut at `index`.
pub fn delete_custom(shortcuts: &Shortcuts, index: usize) -> Vec<Change> {
    let mut custom = shortcuts.custom.clone();
    custom.remove(index);
    vec![custom_change(shortcuts, custom)]
}

/// Leaves `action` without a shortcut: its combination goes to the apps.
pub fn remove(action: Action) -> Vec<Change> {
    vec![(path(action), Some(value("")))]
}

/// `action` back to its default combination, with `shortcuts` the ones in force: asked first, as
/// a combination recorded, when another shortcut has it now.
pub fn reset(shortcuts: &Shortcuts, action: Action) -> Recorded {
    match action.default_keys(shortcuts.modifier) {
        Some(keys) => record(shortcuts, &Target::Action(action), keys),
        None => Recorded::Write(vec![(path(action), None)]),
    }
}

/// Every action back to its default combination; the user's shortcuts stay. Refused, with why,
/// while one of the user's has an action's default, which would clash: not a Tiling one's, which
/// yields to it.
pub fn reset_all(shortcuts: &Shortcuts) -> Result<Vec<Change>, String> {
    let mode = shortcuts.modifier;
    for custom in &shortcuts.custom {
        let pressed = custom.keys.resolved(mode);
        if let Some(&action) = (Action::ALL.iter())
            .filter(|action| !action.is_tiling())
            .find(|action| action.default_keys(mode).map(|keys| keys.resolved(mode)) == Some(pressed))
        {
            return Err(gettext(
                "{keys}, de {action}, é do atalho que roda {command}: mude ou apague antes aquele atalho.",
            )
            .replace("{keys}", &pressed.to_string())
            .replace("{action}", &gettext(about(action).1))
            .replace("{command}", &command_text(&custom.command)));
        }
    }
    Ok(Action::ALL.iter().map(|&action| (path(action), None)).collect())
}

/// Why the user's shortcuts in force are not the file's, which writing them would lose: an
/// entry in error, or shortcuts that clash, which leave none in force.
fn custom_in_error(file: &File<KoemaComp>) -> Option<String> {
    let written = (file.document.as_ref().ok())
        .and_then(|document| document.get("shortcuts")?.get("custom"))
        .map_or(0, |item| {
            item.as_array_of_tables().map_or(0, |tables| tables.len())
        });
    (written != file.loaded.config.shortcuts.custom.len()).then(|| {
        let reasons: Vec<&str> = (file.loaded.rejected.iter())
            .filter(|(key, _)| key.first() == Some(&"shortcuts"))
            .map(|(_, reason)| reason.as_str())
            .collect();
        reasons.join("\n")
    })
}

/// Writes `changes` to `dir`'s `koema-comp.toml` in one step: Koema Comp, which reads every save,
/// never sees half of them (two actions with the same combination for a moment). The user's
/// shortcuts are never written over a list in error in the run mode `mode`: the page could not
/// show them.
pub fn apply(dir: &Path, mode: Modifier, changes: &[Change]) -> Result<(), FileError> {
    if changes.iter().any(|(path, _)| *path == ["shortcuts", "custom"]) {
        let file = File::read_over(dir, &in_force_over(Some(mode)));
        if let Some(why) = custom_in_error(&file) {
            return Err(FileError {
                file: file.path,
                line: None,
                reason: why,
            });
        }
    }
    let changes: Vec<(&[&str], Option<Item>)> = changes
        .iter()
        .map(|(path, item)| (path.as_slice(), item.clone()))
        .collect();
    koema_config::set_all(&koema_config::file_in(dir, KoemaComp::FILE), &changes)
}

/// A command as typed: words split as a shell splits them, without running one.
pub fn parse_command(text: &str) -> Result<Vec<String>, String> {
    let argv = glib::shell_parse_argv(text).map_err(|_| gettext("O comando não se lê: confira as aspas."))?;
    Ok(argv
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect())
}

/// `argv` as [`parse_command`] reads it back.
pub fn command_text(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            match arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c))
            {
                true if !arg.is_empty() => arg.clone(),
                _ => glib::shell_quote(arg).to_string_lossy().into_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
