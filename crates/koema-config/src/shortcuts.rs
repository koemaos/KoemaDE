//! `[shortcuts]` of `koema-comp.toml`: Koema Comp's actions, the keys of each, the user's own
//! shortcuts that run a command, and the programs the shortcuts open.
//!
//! Keys are written as `"Mod+Shift+E"`: modifiers from `Mod`, `Super`, `Alt`, `Ctrl` and
//! `Shift`, then the name of an XKB key, all without regard to case. `Mod` is the run mode's
//! [`Modifier`], so the same file works in Koema Comp's window and in the real session. `""` is no
//! shortcut.

use std::fmt;

use gettextrs::gettext;
use toml_edit::{Array, ArrayOfTables, Item, Table, value};
use xkbcommon::xkb;

use crate::{koema_comp::shortcut_key, noop};
pub use xkbcommon::xkb::Keysym;

/// The key that `Mod` stands for, chosen by the run mode: Alt in a window inside another
/// session, whose compositor keeps the Super shortcuts; Super in the real session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Modifier {
    #[default]
    Alt,
    Super,
}

impl Modifier {
    /// Its name on the canal de consultas: `alt` or `super`.
    pub fn name(self) -> &'static str {
        match self {
            Modifier::Alt => "alt",
            Modifier::Super => "super",
        }
    }

    /// The modifier [`Modifier::name`] gives `name`.
    pub fn named(name: &str) -> Option<Self> {
        [Modifier::Alt, Modifier::Super]
            .into_iter()
            .find(|modifier| modifier.name() == name)
    }
}

/// A combination of keys: the key, matched unshifted (Shift+E is `e`), with exactly the
/// modifiers set held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    /// `Mod`; never set once [`Keys::resolved`].
    pub main: bool,
    pub logo: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub key: Keysym,
}

impl Keys {
    /// `Mod+Shift+E`, or why it is not a combination of keys, in pt-BR.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut keys = Keys {
            main: false,
            logo: false,
            alt: false,
            ctrl: false,
            shift: false,
            key: Keysym::NoSymbol,
        };
        let (modifiers, key) = text.rsplit_once('+').unwrap_or(("", text));
        let key = key.trim();
        for name in modifiers
            .split('+')
            .map(str::trim)
            .filter(|_| !modifiers.is_empty())
        {
            let held = match name.to_lowercase().as_str() {
                "mod" => &mut keys.main,
                "super" => &mut keys.logo,
                "alt" => &mut keys.alt,
                "ctrl" => &mut keys.ctrl,
                "shift" => &mut keys.shift,
                _ => return Err(format!("{} {name}", gettext("modificador desconhecido:"))),
            };
            *held = true;
        }
        if key.is_empty() || key.contains('\0') {
            return Err(gettext(
                "falta a tecla depois dos modificadores, como em \"Mod+Shift+E\"",
            ));
        }
        // the lower case, which is the key unshifted
        keys.key = xkb::keysym_from_name(key, xkb::KEYSYM_CASE_INSENSITIVE);
        if keys.key == Keysym::NoSymbol {
            return Err(format!("{} {key}", gettext("tecla desconhecida:")));
        }
        Ok(keys)
    }

    /// As Koema Comp matches them in the mode whose `Mod` is `modifier`.
    pub fn resolved(self, modifier: Modifier) -> Self {
        Keys {
            main: false,
            logo: self.logo || self.main && modifier == Modifier::Super,
            alt: self.alt || self.main && modifier == Modifier::Alt,
            ..self
        }
    }

    /// Pressed keys (never `main`) as the file writes them in the mode whose `Mod` is
    /// `modifier`: the mode's own key is `Mod`. `None` for what is no combination yet: a
    /// modifier pressed alone, or with no modifier a key apps type or move with (only function,
    /// media and Print keys may be a shortcut alone).
    pub fn written(self, modifier: Modifier) -> Option<Self> {
        let alone = !(self.logo || self.alt || self.ctrl || self.shift);
        let key = self.key;
        let special =
            key.is_function_key() || (0x1008_0000..=0x1008_ffff).contains(&key.raw()) || key == Keysym::Print;
        if key.is_modifier_key() || alone && !special {
            return None;
        }
        let (main, logo, alt) = match modifier {
            Modifier::Alt => (self.alt, self.logo, false),
            Modifier::Super => (self.logo, false, self.alt),
        };
        Some(Keys {
            main,
            logo,
            alt,
            ..self
        })
    }
}

/// The key of a combination as Koema Comp matches it, for the key whose unshifted keysym in each
/// layout of the keymap is `by_layout`, `active` being the layout in use: that layout's, if it
/// is ASCII or no character; else the first other layout's that is a printable ASCII character;
/// else the active one's. The rule of Smithay's `raw_latin_sym_or_raw_current_sym`, which
/// Koema Comp's filter uses: on AZERTY the key 1 is `ampersand`, and on a Russian layout beside a
/// Latin one the key A is `a`.
pub fn matched_key(by_layout: &[Keysym], active: usize) -> Keysym {
    let Some(&own) = by_layout.get(active) else {
        return Keysym::NoSymbol;
    };
    if own.key_char().is_none_or(|c| c.is_ascii()) {
        return own;
    }
    by_layout
        .iter()
        .enumerate()
        .filter(|&(layout, _)| layout != active)
        .map(|(_, &sym)| sym)
        .find(|sym| {
            sym.key_char()
                .is_some_and(|c| c.is_ascii() && !c.is_ascii_control())
        })
        .unwrap_or(own)
}

impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (held, name) in [
            (self.main, "Mod"),
            (self.logo, "Super"),
            (self.alt, "Alt"),
            (self.ctrl, "Ctrl"),
            (self.shift, "Shift"),
        ] {
            if held {
                write!(f, "{name}+")?;
            }
        }
        let name = xkb::keysym_get_name(self.key);
        // a letter as printed on the key
        match name.len() {
            1 => write!(f, "{}", name.to_uppercase()),
            _ => write!(f, "{name}"),
        }
    }
}

/// A key with no modifier: the media keys, which are a shortcut alone.
const fn bare(key: Keysym) -> Option<Keys> {
    Some(Keys {
        main: false,
        logo: false,
        alt: false,
        ctrl: false,
        shift: false,
        key,
    })
}

/// The Print key alone, or with Alt, Ctrl or Shift: the screenshots and the recordings.
const fn print(alt: bool, ctrl: bool, shift: bool) -> Option<Keys> {
    Some(Keys {
        main: false,
        logo: false,
        alt,
        ctrl,
        shift,
        key: Keysym::Print,
    })
}

const fn mods(main: bool, ctrl: bool, shift: bool, key: Keysym) -> Option<Keys> {
    Some(Keys {
        main,
        logo: false,
        alt: !main,
        ctrl,
        shift,
        key,
    })
}

/// Calls `$callback!` with its tokens, a `;`, then each action as `Variant "name" "description",`:
/// the one list the enum and the keys of `koema-comp.toml` are made from.
macro_rules! with_actions {
    ($callback:ident ! ($($args:tt)*)) => {
        $callback! { $($args)* ;
            OpenTerminal "open_terminal" noop("Abre o terminal."),
            OpenBrowser "open_browser" noop("Abre o navegador."),
            CloseWindow "close_window" noop("Fecha a janela ativa."),
            MaximizeWindow "maximize_window" noop("Maximiza a janela ativa."),
            RestoreWindow "restore_window" noop("Restaura a janela ativa."),
            UnminimizeWindow "unminimize_window" noop("Traz de volta a última janela minimizada do monitor."),
            ToggleKeptOnTop "toggle_kept_on_top" noop("Liga ou desliga o Manter por cima na janela ativa: ela fica na frente das janelas comuns, mesmo quando outra recebe o foco; uma janela em tela cheia com o foco fica na frente dela."),
            WindowToLeftMonitor "window_to_left_monitor" noop("Envia a janela ativa ao monitor da esquerda."),
            WindowToRightMonitor "window_to_right_monitor" noop("Envia a janela ativa ao monitor da direita."),
            NewWorkspace "new_workspace" noop("Cria uma Área de Trabalho depois da atual e vai para ela."),
            PreviousWorkspace "previous_workspace" noop("Vai para a Área de Trabalho anterior."),
            NextWorkspace "next_workspace" noop("Vai para a Área de Trabalho seguinte."),
            MoveWindowToPreviousWorkspace "move_window_to_previous_workspace" noop("Move a janela ativa para a Área de Trabalho anterior e vai junto."),
            MoveWindowToNextWorkspace "move_window_to_next_workspace" noop("Move a janela ativa para a Área de Trabalho seguinte e vai junto."),
            SendWindowToPreviousWorkspace "send_window_to_previous_workspace" noop("Envia a janela ativa à Área de Trabalho anterior, sem ir junto."),
            SendWindowToNextWorkspace "send_window_to_next_workspace" noop("Envia a janela ativa à Área de Trabalho seguinte, sem ir junto."),
            RemoveWorkspace "remove_workspace" noop("Remove a Área de Trabalho atual; as janelas dela passam para a vizinha. Padrão: Mod+Ctrl+F4 na sessão real, Mod+Ctrl+W no modo janela."),
            StartMenu "start_menu" noop("Abre ou fecha o Menu Iniciar. Padrão: Mod+S no modo janela; na sessão real, nenhum, porque o Menu abre com um toque de Super."),
            ToggleTiling "toggle_tiling" noop("Liga ou desliga o Tiling na Área de Trabalho atual."),
            FocusLeft "focus_left" noop("Passa o foco à janela da esquerda, numa Área em Tiling."),
            FocusDown "focus_down" noop("Passa o foco à janela de baixo, numa Área em Tiling."),
            FocusUp "focus_up" noop("Passa o foco à janela de cima, numa Área em Tiling."),
            FocusRight "focus_right" noop("Passa o foco à janela da direita, numa Área em Tiling."),
            MoveWindowLeft "move_window_left" noop("Troca a janela ativa de lugar com a da esquerda, numa Área em Tiling."),
            MoveWindowDown "move_window_down" noop("Troca a janela ativa de lugar com a de baixo, numa Área em Tiling."),
            MoveWindowUp "move_window_up" noop("Troca a janela ativa de lugar com a de cima, numa Área em Tiling."),
            MoveWindowRight "move_window_right" noop("Troca a janela ativa de lugar com a da direita, numa Área em Tiling."),
            GrowHorizontally "grow_horizontally" noop("Aumenta a janela ativa na horizontal, numa Área em Tiling."),
            ShrinkHorizontally "shrink_horizontally" noop("Diminui a janela ativa na horizontal, numa Área em Tiling."),
            GrowVertically "grow_vertically" noop("Aumenta a janela ativa na vertical, numa Área em Tiling."),
            ShrinkVertically "shrink_vertically" noop("Diminui a janela ativa na vertical, numa Área em Tiling."),
            NextTilingLayout "next_tiling_layout" noop("Passa a Área de Trabalho ao próximo layout do Tiling. Padrão: Mod+space na sessão real, Mod+Ctrl+space no modo janela."),
            PreviousTilingLayout "previous_tiling_layout" noop("Passa a Área de Trabalho ao layout anterior do Tiling."),
            ToggleFloating "toggle_floating" noop("Tira a janela ativa do layout, flutuando, ou a põe de volta nele, numa Área em Tiling."),
            ToggleMonocle "toggle_monocle" noop("Mostra só a janela ativa, na área inteira, ou volta ao layout, numa Área em Tiling."),
            StackLeft "stack_left" noop("Empilha a janela ativa com a da esquerda, numa pilha que ocupa um pedaço só, numa Área em Tiling."),
            StackDown "stack_down" noop("Empilha a janela ativa com a de baixo, numa pilha que ocupa um pedaço só, numa Área em Tiling."),
            StackUp "stack_up" noop("Empilha a janela ativa com a de cima, numa pilha que ocupa um pedaço só, numa Área em Tiling."),
            StackRight "stack_right" noop("Empilha a janela ativa com a da direita, numa pilha que ocupa um pedaço só, numa Área em Tiling."),
            Unstack "unstack" noop("Tira a janela ativa da pilha dela, para um pedaço próprio logo depois, numa Área em Tiling."),
            UnstackAll "unstack_all" noop("Desfaz todas as pilhas da Área de Trabalho atual, cada janela no seu pedaço, numa Área em Tiling."),
            StackAll "stack_all" noop("Empilha todas as janelas do layout numa pilha só, mostrando a ativa, numa Área em Tiling."),
            StackNext "stack_next" noop("Mostra a janela seguinte da pilha da janela ativa, dando a volta, numa Área em Tiling."),
            StackPrevious "stack_previous" noop("Mostra a janela anterior da pilha da janela ativa, dando a volta, numa Área em Tiling."),
            StackMoveNext "stack_move_next" noop("Leva a janela ativa uma posição adiante na ordem da pilha dela, numa Área em Tiling."),
            StackMovePrevious "stack_move_previous" noop("Leva a janela ativa uma posição atrás na ordem da pilha dela, numa Área em Tiling."),
            ToggleStackNewWindows "toggle_stack_new_windows" noop("Liga ou desliga, na Área de Trabalho atual, o modo em que cada janela nova entra na pilha da janela ativa, numa Área em Tiling."),
            FocusTaskbar "focus_taskbar" noop("Leva o teclado à Barra de Tarefas do monitor: as setas andam pelos itens dela, Enter faz o clique e Esc devolve o teclado à janela; apertado de novo, também devolve."),
            FocusIsland "focus_island" noop("Leva o teclado à Ilha do monitor: Tab e as setas andam pelos Widgets, Enter faz o clique, cima e baixo mudam o valor de quem tem roda e Esc devolve o teclado à janela; apertado de novo, também devolve."),
            ShowDesktop "show_desktop" noop("Mostra a área de trabalho: minimiza todas as janelas à vista da Área de Trabalho do monitor; pedida de novo, devolve as mesmas janelas."),
            ShowShortcuts "show_shortcuts" noop("Abre o Painel de Configurações na lista de todos os atalhos. Padrão: Mod+Shift+A."),
            SwitchWindows "switch_windows" noop("Alterna entre as janelas de todas as Áreas de Trabalho, a usada mais recentemente primeiro: segure o modificador e aperte a tecla de novo para avançar (com Shift, para voltar); soltar o modificador escolhe a janela e Esc cancela. Padrão: Alt+Tab na sessão real; no modo janela, Mod+Ctrl+Tab, porque o Alt+Tab é do sistema hospedeiro."),
            SwitchLayout "switch_layout" noop("Alterna para o próximo layout do teclado."),
            ToggleScreenReader "toggle_screen_reader" noop("Liga ou desliga o leitor de tela (Orca), na sessão, na tela de login e na de bloqueio, e avisa em voz alta. Padrão: Super+Alt+S (na janela, sem atalho)."),
            Lock "lock" noop("Bloqueia a sessão: a tela de bloqueio pede a senha para devolvê-la. Padrão: Mod+Escape na sessão real; no modo janela, nenhum, porque lá ela não bloqueia nada."),
            Quit "quit" noop("Encerra a sessão. Não pode ficar sem atalho."),
            Screenshot "screenshot" noop("Abre a barra de captura no monitor em que o ponteiro está: a tela escurece e a pessoa escolhe entre foto e vídeo e entre área, janela e tela inteira; arrastar uma área tira a foto ou começa a gravar na hora (Esc desiste). A foto vai para a pasta Imagens e para a área de transferência, sem o ponteiro. Sem a barra (sem o Koema Shell), captura a tela inteira de uma vez. Com uma gravação em andamento, para a gravação. Padrão: a tecla Print."),
            ScreenshotArea "screenshot_area" noop("Captura uma área da tela: a tela escurece e a pessoa arrasta o retângulo com o mouse (Esc cancela). Padrão: Shift+Print."),
            ScreenshotWindow "screenshot_window" noop("Captura a janela ativa, com a barra de título e as bordas. Padrão: Alt+Print."),
            RecordScreen "record_screen" noop("Grava o monitor em que o ponteiro está, com o som que o computador toca e sem o microfone; a gravação vai para a pasta Vídeos, em Gravações de tela. Apertada durante uma gravação, para a gravação. Padrão: Ctrl+Print."),
            RecordArea "record_area" noop("Grava uma área da tela: a tela escurece e a pessoa arrasta o retângulo com o mouse (Esc cancela); a gravação tem o som que o computador toca e não tem o microfone. Apertada durante uma gravação, para a gravação. Padrão: Ctrl+Shift+Print."),
            VolumeUp "volume_up" noop("Aumenta o volume da saída de som, 5% por vez, e mostra na tela. Padrão: a tecla de volume mais."),
            VolumeDown "volume_down" noop("Diminui o volume da saída de som, 5% por vez, e mostra na tela. Padrão: a tecla de volume menos."),
            VolumeMute "volume_mute" noop("Silencia a saída de som, ou devolve o som, e mostra na tela. Padrão: a tecla de mudo."),
            MicrophoneMute "microphone_mute" noop("Silencia o microfone padrão, ou o devolve, e mostra na tela. Padrão: a tecla de microfone mudo."),
            BrightnessUp "brightness_up" noop("Aumenta o brilho da tela, 5% por vez, e mostra na tela. Padrão: a tecla de brilho mais."),
            BrightnessDown "brightness_down" noop("Diminui o brilho da tela, 5% por vez, e mostra na tela. Padrão: a tecla de brilho menos."),
            MediaPlayPause "media_play_pause" noop("Toca ou pausa o tocador de mídia em uso. Padrão: a tecla de tocar."),
            MediaNext "media_next" noop("Passa o tocador de mídia em uso à faixa seguinte. Padrão: a tecla de próxima."),
            MediaPrevious "media_previous" noop("Passa o tocador de mídia em uso à faixa anterior. Padrão: a tecla de anterior."),
            MediaStop "media_stop" noop("Para o tocador de mídia em uso. Padrão: a tecla de parar."),
        }
    };
}
pub(crate) use with_actions;

macro_rules! define_actions {
    (; $($action:ident $name:literal $description:expr,)*) => {
        /// What a shortcut of Koema Comp does.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Action {
            $($action,)*
        }

        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$action,)*];

            /// Its key in `[shortcuts]`, which never changes.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Action::$action => $name,)*
                }
            }

            /// What it does, in pt-BR, untranslated: what the Painel de Configurações shows
            /// through `gettext`.
            pub const fn description(self) -> &'static str {
                match self {
                    $(Action::$action => $description,)*
                }
            }
        }
    };
}

with_actions!(define_actions!());

impl Action {
    /// Its keys when the file gives it none, in the mode whose `Mod` is `modifier`.
    pub const fn default_keys(self, modifier: Modifier) -> Option<Keys> {
        let window = matches!(modifier, Modifier::Alt);
        match self {
            Action::OpenTerminal => mods(true, false, false, Keysym::Return),
            Action::CloseWindow => mods(false, false, false, Keysym::F4),
            Action::MaximizeWindow => mods(true, false, false, Keysym::Up),
            Action::RestoreWindow => mods(true, false, false, Keysym::Down),
            // shortcut: provisional, so a window is never stuck minimised while the Koema Shell is
            // down; drop the default once the Shell restores windows by itself after a crash
            Action::UnminimizeWindow => mods(true, false, true, Keysym::m),
            Action::ToggleKeptOnTop => mods(true, false, false, Keysym::p),
            Action::WindowToLeftMonitor => mods(true, false, true, Keysym::Left),
            Action::WindowToRightMonitor => mods(true, false, true, Keysym::Right),
            Action::NewWorkspace => mods(true, true, false, Keysym::d),
            Action::PreviousWorkspace => mods(true, true, false, Keysym::Left),
            Action::NextWorkspace => mods(true, true, false, Keysym::Right),
            Action::MoveWindowToPreviousWorkspace => mods(true, true, true, Keysym::Left),
            Action::MoveWindowToNextWorkspace => mods(true, true, true, Keysym::Right),
            // Ctrl + Alt + F4 switches the host's TTY before Koema Comp's window sees it
            Action::RemoveWorkspace if window => mods(true, true, false, Keysym::w),
            Action::RemoveWorkspace => mods(true, true, false, Keysym::F4),
            // the real session taps Super: Super + S stays the app's
            Action::StartMenu if window => mods(true, false, false, Keysym::s),
            Action::Quit => mods(true, false, true, Keysym::e),
            // the window mode locks nothing: the lock is the host session's
            Action::Lock if window => None,
            Action::Lock => mods(true, false, false, Keysym::Escape),
            Action::ToggleTiling => mods(true, false, false, Keysym::t),
            Action::FocusLeft => mods(true, false, false, Keysym::h),
            Action::FocusDown => mods(true, false, false, Keysym::j),
            Action::FocusUp => mods(true, false, false, Keysym::k),
            Action::FocusRight => mods(true, false, false, Keysym::l),
            Action::MoveWindowLeft => mods(true, false, true, Keysym::h),
            Action::MoveWindowDown => mods(true, false, true, Keysym::j),
            Action::MoveWindowUp => mods(true, false, true, Keysym::k),
            Action::MoveWindowRight => mods(true, false, true, Keysym::l),
            // matched unshifted: Shift + = types `plus`, and Shift + - `underscore`
            Action::GrowHorizontally => mods(true, false, false, Keysym::equal),
            Action::ShrinkHorizontally => mods(true, false, false, Keysym::minus),
            Action::GrowVertically => mods(true, false, true, Keysym::equal),
            Action::ShrinkVertically => mods(true, false, true, Keysym::minus),
            // Alt + Space opens the Plasma's KRunner before Koema Comp's window sees it
            Action::NextTilingLayout if window => mods(true, true, false, Keysym::space),
            Action::NextTilingLayout => mods(true, false, false, Keysym::space),
            Action::PreviousTilingLayout => mods(true, false, true, Keysym::space),
            Action::ToggleFloating => mods(true, false, false, Keysym::f),
            Action::ToggleMonocle => mods(true, false, true, Keysym::f),
            Action::StackLeft => mods(true, true, false, Keysym::h),
            Action::StackDown => mods(true, true, false, Keysym::j),
            Action::StackUp => mods(true, true, false, Keysym::k),
            Action::StackRight => mods(true, true, false, Keysym::l),
            Action::Unstack => mods(true, false, false, Keysym::u),
            Action::UnstackAll => mods(true, false, true, Keysym::u),
            Action::StackAll => mods(true, true, false, Keysym::s),
            Action::StackNext => mods(true, false, false, Keysym::bracketright),
            Action::StackPrevious => mods(true, false, false, Keysym::bracketleft),
            Action::StackMoveNext => mods(true, false, true, Keysym::bracketright),
            Action::StackMovePrevious => mods(true, false, true, Keysym::bracketleft),
            Action::ToggleStackNewWindows => mods(true, true, false, Keysym::a),
            Action::ShowDesktop => mods(true, false, false, Keysym::d),
            Action::FocusTaskbar => mods(true, false, false, Keysym::b),
            Action::FocusIsland => mods(true, false, true, Keysym::b),
            Action::ShowShortcuts => mods(true, false, true, Keysym::a),
            Action::ToggleScreenReader if window => None,
            Action::ToggleScreenReader => Some(Keys {
                main: false,
                logo: true,
                alt: true,
                ctrl: false,
                shift: false,
                key: Keysym::s,
            }),
            // literally Alt, not Mod, in the real session; the host's window mode keeps Alt+Tab
            Action::SwitchWindows if window => mods(true, true, false, Keysym::Tab),
            Action::SwitchWindows => mods(false, false, false, Keysym::Tab),
            Action::Screenshot => print(false, false, false),
            Action::ScreenshotArea => print(false, false, true),
            Action::ScreenshotWindow => print(true, false, false),
            Action::RecordScreen => print(false, true, false),
            Action::RecordArea => print(false, true, true),
            Action::VolumeUp => bare(Keysym::XF86_AudioRaiseVolume),
            Action::VolumeDown => bare(Keysym::XF86_AudioLowerVolume),
            Action::VolumeMute => bare(Keysym::XF86_AudioMute),
            Action::MicrophoneMute => bare(Keysym::XF86_AudioMicMute),
            Action::BrightnessUp => bare(Keysym::XF86_MonBrightnessUp),
            Action::BrightnessDown => bare(Keysym::XF86_MonBrightnessDown),
            Action::MediaPlayPause => bare(Keysym::XF86_AudioPlay),
            Action::MediaNext => bare(Keysym::XF86_AudioNext),
            Action::MediaPrevious => bare(Keysym::XF86_AudioPrev),
            Action::MediaStop => bare(Keysym::XF86_AudioStop),
            Action::OpenBrowser
            | Action::SendWindowToPreviousWorkspace
            | Action::SendWindowToNextWorkspace
            | Action::SwitchLayout
            | Action::StartMenu => None,
        }
    }

    /// Whether its default yields to a shortcut the file gives its keys: the Tiling's, the
    /// lock's, show-desktop's, the taskbar's and the Ilha's, the media keys' and the screenshots', which came after users had files.
    pub const fn yields(self) -> bool {
        self.is_tiling()
            || self.is_media_key()
            || matches!(
                self,
                Action::Screenshot
                    | Action::ScreenshotArea
                    | Action::ScreenshotWindow
                    | Action::RecordScreen
                    | Action::RecordArea
            )
            || matches!(
                self,
                Action::Lock
                    | Action::ToggleKeptOnTop
                    | Action::ShowDesktop
                    | Action::FocusTaskbar
                    | Action::FocusIsland
                    | Action::ShowShortcuts
                    | Action::ToggleScreenReader
                    | Action::SwitchWindows
            )
    }

    /// The volume, microphone, brightness and media keys: the Koema Shell does them, and shows
    /// them on screen.
    pub const fn is_media_key(self) -> bool {
        use Action::*;
        matches!(
            self,
            VolumeUp
                | VolumeDown
                | VolumeMute
                | MicrophoneMute
                | BrightnessUp
                | BrightnessDown
                | MediaPlayPause
                | MediaNext
                | MediaPrevious
                | MediaStop
        )
    }

    /// The Tiling's, whose defaults came after users had files: each default yields to a
    /// shortcut the file gives its keys, rather than clash with it.
    pub const fn is_tiling(self) -> bool {
        use Action::*;
        matches!(
            self,
            ToggleTiling
                | FocusLeft
                | FocusDown
                | FocusUp
                | FocusRight
                | MoveWindowLeft
                | MoveWindowDown
                | MoveWindowUp
                | MoveWindowRight
                | GrowHorizontally
                | ShrinkHorizontally
                | GrowVertically
                | ShrinkVertically
                | NextTilingLayout
                | PreviousTilingLayout
                | ToggleFloating
                | ToggleMonocle
                | StackLeft
                | StackDown
                | StackUp
                | StackRight
                | Unstack
                | UnstackAll
                | StackAll
                | StackNext
                | StackPrevious
                | StackMoveNext
                | StackMovePrevious
                | ToggleStackNewWindows
        )
    }
}

/// A shortcut of the user's: `[[shortcuts.custom]]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Custom {
    pub keys: Keys,
    /// The program and its arguments, run without a shell.
    pub command: Vec<String>,
}

/// What a combination of keys in force does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    Action(Action),
    /// The user's shortcut at this place of [`Shortcuts::custom`].
    Custom(usize),
}

/// `[shortcuts]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcuts {
    /// What `Mod` stands for. Not a key of the file: the run mode's, which [`crate::load`]
    /// keeps from the model in force.
    pub modifier: Modifier,
    /// The actions the file gives keys other than their default, or none (`None`), and the
    /// Tiling ones whose default yielded to a shortcut of the file (`None`).
    pub changed: Vec<(Action, Option<Keys>)>,
    pub custom: Vec<Custom>,
    /// The desktop id of the terminal; `""`: `$TERMINAL`, or else foot, or else the first installed terminal by its name.
    pub terminal: String,
    /// The desktop id of the browser; `""`: the system's browser for web pages.
    pub browser: String,
    /// Whether a tap of Super alone opens the Menu Iniciar, in the real session.
    pub super_tap: bool,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            modifier: Modifier::default(),
            changed: vec![],
            custom: vec![],
            terminal: String::new(),
            browser: String::new(),
            super_tap: true,
        }
    }
}

impl Shortcuts {
    /// The keys of `action` in force, as the file writes them.
    pub fn keys(&self, action: Action) -> Option<Keys> {
        match self.changed.iter().find(|(a, _)| *a == action) {
            Some(&(_, keys)) => keys,
            None => action.default_keys(self.modifier),
        }
    }

    /// Every shortcut in force, its keys [resolved](Keys::resolved) as Koema Comp matches them.
    pub fn bound(&self) -> impl Iterator<Item = (Keys, Bound)> + '_ {
        let actions = Action::ALL
            .iter()
            .filter_map(|&action| Some((self.keys(action)?, Bound::Action(action))));
        let custom = (self.custom.iter().enumerate()).map(|(i, custom)| (custom.keys, Bound::Custom(i)));
        actions
            .chain(custom)
            .map(|(keys, bound)| (keys.resolved(self.modifier), bound))
    }

    pub(crate) fn item(&self, action: Action) -> Item {
        value(
            self.keys(action)
                .map_or_else(String::new, |keys| keys.to_string()),
        )
    }

    pub(crate) fn set(&mut self, action: Action, item: &Item) -> Result<(), String> {
        let text = item.as_str().ok_or_else(|| {
            gettext("precisa ser uma combinação como \"Mod+Shift+E\", ou \"\" para nenhuma")
        })?;
        let keys = match text.trim() {
            "" if action == Action::Quit => {
                return Err(gettext("encerrar a sessão não pode ficar sem atalho"));
            }
            "" => None,
            text => Some(Keys::parse(text)?),
        };
        self.changed.retain(|(a, _)| *a != action);
        self.changed.push((action, keys));
        Ok(())
    }

    /// `custom` as `[[shortcuts.custom]]` writes it.
    pub fn custom_item(&self) -> Item {
        let mut tables = ArrayOfTables::new();
        for custom in &self.custom {
            let mut table = Table::new();
            table["keys"] = value(custom.keys.to_string());
            table["command"] = value(custom.command.iter().collect::<Array>());
            tables.push(table);
        }
        Item::ArrayOfTables(tables)
    }
}

/// A desktop id, as `terminal` and `browser` take it: `org.kde.konsole.desktop`.
pub(crate) fn desktop_id(item: &Item) -> Result<String, String> {
    item.as_str()
        .filter(|id| id.is_empty() || id.ends_with(".desktop") && !id.contains('/'))
        .map(str::to_owned)
        .ok_or_else(|| {
            gettext(
                "precisa ser o nome do arquivo de aplicativo, como \
                 \"org.kde.konsole.desktop\", ou \"\" para o padrão",
            )
        })
}

/// One `[[shortcuts.custom]]`.
fn read_custom(table: &Table) -> Result<Custom, String> {
    if let Some((name, _)) = table.iter().find(|(name, _)| !["keys", "command"].contains(name)) {
        return Err(format!("{} {name}", gettext("chave desconhecida:")));
    }
    let keys = table
        .get("keys")
        .and_then(Item::as_str)
        .ok_or_else(|| gettext("falta a combinação, como \"Mod+B\""))
        .and_then(Keys::parse)
        .map_err(|reason| format!("keys: {reason}"))?;
    let command: Option<Vec<String>> = table
        .get("command")
        .and_then(Item::as_array)
        .and_then(|array| array.iter().map(|arg| arg.as_str().map(str::to_owned)).collect());
    match command {
        Some(command) if !command.is_empty() => Ok(Custom { keys, command }),
        _ => Err(format!(
            "command: {}",
            gettext("precisa ser o programa e os argumentos dele, como [\"firefox\", \"--new-window\"]")
        )),
    }
}

/// What the keys of `[shortcuts]` alone cannot check: the entries of `[[shortcuts.custom]]`, and
/// two shortcuts with the same keys in the run mode, an error of both. On a clash, the actions
/// and the user's shortcuts keep the ones in force. A Tiling default the file does not write
/// yields to a shortcut of the file with its keys: the action goes without keys, an error of its
/// key on the line of that shortcut.
pub(crate) fn check(
    config: &mut Shortcuts,
    in_force: &Shortcuts,
    document: &Table,
    line: &dyn Fn(usize) -> usize,
) -> Vec<crate::Rejected> {
    let custom_key = shortcut_key("custom");
    config.modifier = in_force.modifier;
    let modifier = config.modifier;
    // keys written as the mode's default are the default
    config
        .changed
        .retain(|&(action, keys)| keys != action.default_keys(modifier));
    let section = document.get("shortcuts").and_then(Item::as_table_like);
    let mut errors = Vec::new();
    let mut custom_lines = Vec::new();
    if let Some(item) = section.and_then(|section| section.get("custom")) {
        match crate::koema_comp::tables(item) {
            Some(tables) => {
                for table in tables {
                    let at = table.span().map(|span| line(span.start));
                    match read_custom(table) {
                        Ok(custom) => {
                            config.custom.push(custom);
                            custom_lines.push(at);
                        }
                        Err(reason) => errors.push((custom_key, at, reason)),
                    }
                }
            }
            // the key's error is given already
            None => config.custom = in_force.custom.clone(),
        }
    }
    if !errors.is_empty() {
        config.custom = in_force.custom.clone();
        custom_lines.clear();
    }
    let name = |bound: Bound| match bound {
        Bound::Action(action) => action.name(),
        Bound::Custom(_) => "custom",
    };
    let key = |bound: Bound| shortcut_key(name(bound));
    let at = |bound: Bound| match bound {
        Bound::Action(action) => section
            .and_then(|section| section.key(action.name()))
            .and_then(|key| key.span())
            .map(|span| line(span.start)),
        Bound::Custom(i) => custom_lines.get(i).copied().flatten(),
    };
    // defaults never clash with each other, so whatever has a Tiling default's keys is the file's
    let bound: Vec<(Keys, Bound)> = config.bound().collect();
    let mut yielded = Vec::new();
    for &(keys, this) in &bound {
        let Bound::Action(action) = this else { continue };
        let written = section.is_some_and(|section| section.contains_key(action.name()));
        if !action.yields() || written {
            continue;
        }
        let Some(&(_, other)) = bound.iter().find(|&&(k, b)| k == keys && b != this) else {
            continue;
        };
        let reason = gettext("a combinação {keys} é de {other} no arquivo: fica sem atalho")
            .replace("{keys}", &config.keys(action).unwrap_or(keys).to_string())
            .replace("{other}", name(other));
        yielded.push((action, (key(this), at(other), reason)));
    }
    for &(action, _) in &yielded {
        config.changed.push((action, None));
    }
    let bound: Vec<(Keys, Bound)> = config.bound().collect();
    let mut clashed = false;
    for &(keys, this) in &bound {
        let Some(&(_, other)) = bound.iter().find(|&&(k, b)| k == keys && b != this) else {
            continue;
        };
        clashed = true;
        let written = match this {
            Bound::Action(action) => config.keys(action),
            Bound::Custom(i) => Some(config.custom[i].keys),
        };
        let reason = gettext("a combinação {keys} também é de {other}")
            .replace("{keys}", &written.unwrap_or(keys).to_string())
            .replace("{other}", name(other));
        errors.push((key(this), at(this), reason));
    }
    if clashed {
        config.changed = in_force.changed.clone();
        config.custom = in_force.custom.clone();
    } else {
        // on a clash the file's shortcuts are not in force, nor is what yielded to them
        errors.extend(yielded.into_iter().map(|(_, error)| error));
    }
    errors
}
