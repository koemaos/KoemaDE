//! Koema Comp's keyboard shortcuts: those of `[shortcuts]` in `koema-comp.toml` (each action's
//! default unless the file says otherwise, and the user's own), matched before a key reaches the
//! focused app.

use std::{ffi::OsString, process::Command};

use gettextrs::gettext;
use gio::prelude::*;
pub use koema_config::shortcuts::Modifier;
use koema_config::shortcuts::{Action, Bound, Keys};
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::{FilterResult, Keycode, Keysym, KeysymHandle, ModifiersState},
};

use crate::{
    failed,
    state::State,
    tiling::{Area, layout::Direction},
    window::WindowElement,
};

/// Whether the key `modifier` stands for is held.
pub(crate) fn held(modifier: Modifier, mods: &ModifiersState) -> bool {
    match modifier {
        Modifier::Alt => mods.alt,
        Modifier::Super => mods.logo,
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Shortcut {
    Action(Action),
    /// A shortcut of the user's: the program and its arguments.
    Command(Vec<String>),
    /// To the TTY with this number (the real session's Ctrl+Alt+F1 to F12).
    SwitchVt(i32),
    /// Esc while the area of a screenshot is chosen.
    CancelArea,
    /// The window switcher's chord with Shift added: the selection goes back.
    SwitchBack,
    /// Esc while the window switcher is open.
    CancelSwitcher,
    /// Esc while a drag of a Wayland app's is under way.
    CancelDrag,
    /// A key that goes nowhere.
    Ignore,
}

impl State {
    /// The modifier of Koema Comp's shortcuts and drags, which the run mode chooses.
    pub(crate) fn modifier(&self) -> Modifier {
        self.config.shortcuts.modifier
    }

    /// Sets the modifier of Koema Comp's shortcuts and drags. Set it before
    /// [`State::load_config`], which checks the shortcuts of the file for it.
    pub fn set_modifier(&mut self, modifier: Modifier) {
        self.config.shortcuts.modifier = modifier;
    }

    /// Keeps a shortcut's key from the focused app: its press runs the action, and its release
    /// goes nowhere either, even if the modifiers were let go first.
    pub(crate) fn filter_shortcut(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        mods: &ModifiersState,
        keysym: KeysymHandle<'_>,
    ) -> FilterResult<Option<Shortcut>> {
        let suppressed = self.suppressed_keys.iter().position(|&k| k == keycode);
        if state == KeyState::Released {
            self.note_switcher_release(mods);
            return match suppressed {
                Some(i) => {
                    self.suppressed_keys.swap_remove(i);
                    FilterResult::Intercept(None)
                }
                None => FilterResult::Forward,
            };
        }
        let is_super = |sym: &Keysym| matches!(*sym, Keysym::Super_L | Keysym::Super_R);
        let alone = is_super(&keysym.modified_sym()) || keysym.raw_syms().iter().any(is_super);
        // any other key, a shortcut's or an app's, or another modifier held, is not a tap
        let tap = (self.modifier() == Modifier::Super
            && self.config.shortcuts.super_tap
            && alone
            && !mods.ctrl
            && !mods.alt
            && !mods.shift)
            .then_some(keycode);
        // the keymap turns Ctrl+Alt+F1 to F12 into these keys, before any shortcut of the file
        let vt = keysym
            .modified_sym()
            .raw()
            .checked_sub(Keysym::XF86_Switch_VT_1.raw())
            .map(|vt| vt + 1)
            .filter(|&vt| self.switch_vt.is_some() && vt <= 12);
        let mut shortcut = match vt {
            Some(vt) => Some(Shortcut::SwitchVt(vt as i32)),
            None => keysym
                .raw_latin_sym_or_raw_current_sym()
                .and_then(|key| self.find(mods, key)),
        };
        let mut tap = tap;
        // the Painel de Configurações records a shortcut: it gets the keys, but never those that
        // get the user out
        if self.shortcuts_inhibited() {
            shortcut =
                shortcut.filter(|s| matches!(s, Shortcut::Action(Action::Quit) | Shortcut::SwitchVt(_)));
            tap = None;
        }
        // the area of a screenshot is being chosen: the keyboard is its alone, but for Esc, which
        // cancels, and the ways out
        if self.choosing_area() {
            // with the capture bar shown the keyboard is the bar's too (Tab, Enter, the screen
            // reader), and Print, like Esc, ends the choice
            let shown = self.capture_bar_shown();
            let bar = shown
                && self
                    .focused_layer()
                    .is_some_and(|layer| layer.namespace() == crate::screenshot::CAPTURE_BAR);
            shortcut = match keysym.modified_sym() {
                Keysym::Escape => Some(Shortcut::CancelArea),
                _ => match shortcut {
                    Some(Shortcut::Action(Action::Screenshot)) if shown => shortcut,
                    Some(Shortcut::Action(Action::Quit) | Shortcut::SwitchVt(_)) => shortcut,
                    _ if bar => None,
                    _ => Some(Shortcut::Ignore),
                },
            };
            tap = None;
        }
        // the window switcher is open: the keyboard is its alone, but for its key, which moves the
        // selection, Esc, which cancels, the modifiers, which the apps still get, and the ways out
        if self.switcher.is_some() {
            let modifier = keysym.raw_syms().iter().any(|sym| sym.is_modifier_key())
                || keysym.modified_sym().is_modifier_key();
            shortcut = match keysym.modified_sym() {
                Keysym::Escape => Some(Shortcut::CancelSwitcher),
                _ => shortcut
                    .filter(|s| {
                        matches!(
                            s,
                            Shortcut::Action(Action::Quit | Action::SwitchWindows)
                                | Shortcut::SwitchBack
                                | Shortcut::SwitchVt(_)
                        )
                    })
                    .or((!modifier).then_some(Shortcut::Ignore)),
            };
            tap = None;
        }
        // a drag of a Wayland app's is under way: Esc cancels it here, whichever app has the
        // keyboard, as GTK would only do if its window had the key (an X11 source's own app
        // gets Esc and cancels itself)
        if self.wayland_drag && shortcut.is_none() && keysym.modified_sym() == Keysym::Escape {
            shortcut = Some(Shortcut::CancelDrag);
            tap = None;
        }
        // locked: another TTY, the keyboard's layout, to type the password, the lock again, to
        // bring back a lock screen that died, and the volume and the brightness; no more
        if self.is_locked() {
            shortcut = shortcut.filter(|s| {
                matches!(
                    s,
                    Shortcut::Action(
                        Action::SwitchLayout
                            | Action::ToggleScreenReader
                            | Action::Lock
                            | Action::VolumeUp
                            | Action::VolumeDown
                            | Action::VolumeMute
                            | Action::MicrophoneMute
                            | Action::BrightnessUp
                            | Action::BrightnessDown
                    ) | Shortcut::SwitchVt(_)
                )
            });
            tap = None;
        }
        // the login screen: the way out to a text TTY, and nothing else
        if self.login_mode {
            shortcut = shortcut.filter(|s| {
                matches!(
                    s,
                    Shortcut::Action(Action::ToggleScreenReader) | Shortcut::SwitchVt(_)
                )
            });
            tap = None;
        }
        self.super_tap = tap;
        match shortcut {
            Some(shortcut) => {
                if suppressed.is_none() {
                    self.suppressed_keys.push(keycode);
                }
                FilterResult::Intercept(Some(shortcut))
            }
            None => {
                // a release lost while Koema Comp lacked the focus must not eat this key's next one
                if let Some(i) = suppressed {
                    self.suppressed_keys.swap_remove(i);
                }
                FilterResult::Forward
            }
        }
    }

    /// The shortcut of the unshifted `key` with exactly `mods` held.
    fn find(&self, mods: &ModifiersState, key: Keysym) -> Option<Shortcut> {
        let pressed = Keys {
            main: false,
            logo: mods.logo,
            alt: mods.alt,
            ctrl: mods.ctrl,
            shift: mods.shift,
            key,
        };
        let shortcuts = &self.config.shortcuts;
        let found = shortcuts.bound().find(|(keys, _)| *keys == pressed);
        // the switcher's chord with Shift added goes back through it, unless that is a chord
        let back = Keys {
            shift: false,
            ..pressed
        };
        let back = shortcuts
            .bound()
            .any(|(keys, bound)| keys == back && matches!(bound, Bound::Action(Action::SwitchWindows)));
        let (_, bound) = match found {
            Some(found) => found,
            None if pressed.shift && back => return Some(Shortcut::SwitchBack),
            None => return None,
        };
        Some(match bound {
            Bound::Action(action) => Shortcut::Action(action),
            Bound::Custom(i) => Shortcut::Command(shortcuts.custom[i].command.clone()),
        })
    }

    pub(crate) fn run_shortcut(&mut self, shortcut: Shortcut, time: InputTime) {
        let action = match shortcut {
            Shortcut::Action(action) => action,
            Shortcut::Command(command) => {
                return spawn(&command[0], command[1..].iter().map(OsString::from).collect());
            }
            Shortcut::CancelArea => {
                self.cancel_screenshots();
                return self.pointer_back_to_the_apps();
            }
            Shortcut::SwitchBack => return self.switch_windows(true),
            Shortcut::CancelSwitcher => return self.cancel_switcher(),
            // the source hears `cancelled` and nothing is offered or dropped
            Shortcut::CancelDrag => return self.end_grab(),
            Shortcut::Ignore => return,
            Shortcut::SwitchVt(vt) => {
                if let Some(switch_vt) = &mut self.switch_vt {
                    switch_vt(vt);
                }
                return;
            }
        };
        let (active, area) = (self.focused_window(), self.active_area());
        self.followed_by_the_pointer(|state| state.run_action(action, active, area, time));
    }

    /// Does `action` as its shortcut would, on `active` instead of the focused window when it
    /// is one of those that act on a window given to them, and on `area` instead of the Área de
    /// Trabalho the shortcuts act on when it is one of those that act on one.
    pub(crate) fn run_action(
        &mut self,
        action: Action,
        active: Option<WindowElement>,
        area: Option<Area>,
        time: InputTime,
    ) {
        if let Some(area) = &area {
            match action {
                Action::NewWorkspace => return self.new_workspace_after(area, time),
                Action::ToggleTiling => return self.toggle_tiling_in(area),
                Action::NextTilingLayout => return self.cycle_tiling_layout(area, 1),
                Action::PreviousTilingLayout => return self.cycle_tiling_layout(area, -1),
                Action::UnstackAll => return self.unstack_all(area),
                Action::StackAll => return self.stack_all(area),
                Action::ToggleStackNewWindows => return self.toggle_stack_new_windows(area),
                _ => {}
            }
        }
        match (action, active) {
            (Action::OpenTerminal, _) => self.open_terminal(),
            (Action::OpenBrowser, _) => self.open_browser(),
            (Action::CloseWindow, Some(window)) => window.close(),
            (Action::MaximizeWindow, Some(window)) => self.set_maximized(&window, true),
            (Action::RestoreWindow, Some(window)) => self.set_maximized(&window, false),
            (Action::UnminimizeWindow, _) => self.unminimize_last(),
            (Action::ToggleKeptOnTop, Some(window)) => self.toggle_kept_on_top(&window),
            (Action::WindowToLeftMonitor, Some(window)) => self.send_to_output(&window, -1),
            (Action::WindowToRightMonitor, Some(window)) => self.send_to_output(&window, 1),
            (Action::PreviousWorkspace, _) => self.switch_workspace(-1, time),
            (Action::NextWorkspace, _) => self.switch_workspace(1, time),
            (Action::MoveWindowToPreviousWorkspace, Some(window)) => {
                self.move_to_workspace(&window, -1, true, time)
            }
            (Action::MoveWindowToNextWorkspace, Some(window)) => {
                self.move_to_workspace(&window, 1, true, time)
            }
            (Action::SendWindowToPreviousWorkspace, Some(window)) => {
                self.move_to_workspace(&window, -1, false, time)
            }
            (Action::SendWindowToNextWorkspace, Some(window)) => {
                self.move_to_workspace(&window, 1, false, time)
            }
            (Action::RemoveWorkspace, _) => self.remove_workspace(time),
            (Action::StartMenu, _) => self.ask_for_start_menu(),
            (Action::FocusTaskbar, _) => self.ask_for_taskbar_keyboard(),
            (Action::FocusIsland, _) => self.ask_for_island_keyboard(),
            (Action::ShowDesktop, _) => {
                if let Some(output) = self.workspace_output() {
                    self.show_desktop(&output);
                }
            }
            (
                action @ (Action::VolumeUp
                | Action::VolumeDown
                | Action::VolumeMute
                | Action::MicrophoneMute
                | Action::BrightnessUp
                | Action::BrightnessDown
                | Action::MediaPlayPause
                | Action::MediaNext
                | Action::MediaPrevious
                | Action::MediaStop),
                _,
            ) => self.tell_media_key(action),
            (Action::Screenshot, _) => self.capture_key(),
            (Action::RecordScreen, _) => self.record_screen_key(),
            (Action::RecordArea, _) => self.record_area_key(),
            (Action::ScreenshotArea, _) => self.screenshot_choose_area(),
            (Action::ScreenshotWindow, Some(window)) => self.screenshot_of_window(window),
            (Action::ShowShortcuts, _) => self.show_shortcuts(),
            (Action::SwitchWindows, _) => self.switch_windows(false),
            (Action::SwitchLayout, _) => self.switch_layout(),
            (Action::Lock, _) => self.ask_for_lock(),
            (Action::ToggleScreenReader, _) => self.toggle_screen_reader(),
            (Action::Quit, _) => self.quit_requested = true,
            // the Tiling's actions, declared at once; each does nothing until the
            // Tiling is on
            (Action::FocusLeft, _) => self.focus_tile_beside(Direction::Left),
            (Action::FocusDown, _) => self.focus_tile_beside(Direction::Down),
            (Action::FocusUp, _) => self.focus_tile_beside(Direction::Up),
            (Action::FocusRight, _) => self.focus_tile_beside(Direction::Right),
            // that also with no window, to show the layout again
            (Action::ToggleMonocle, window) => self.toggle_monocle(window.as_ref(), area),
            (Action::ToggleFloating, Some(window)) => self.toggle_floating_of(&window),
            (Action::MoveWindowLeft, Some(window)) => self.move_tile(&window, Direction::Left),
            (Action::MoveWindowDown, Some(window)) => self.move_tile(&window, Direction::Down),
            (Action::MoveWindowUp, Some(window)) => self.move_tile(&window, Direction::Up),
            (Action::MoveWindowRight, Some(window)) => self.move_tile(&window, Direction::Right),
            (Action::GrowHorizontally, Some(window)) => self.resize_tile(&window, false, true),
            (Action::ShrinkHorizontally, Some(window)) => self.resize_tile(&window, false, false),
            (Action::GrowVertically, Some(window)) => self.resize_tile(&window, true, true),
            (Action::ShrinkVertically, Some(window)) => self.resize_tile(&window, true, false),
            (Action::StackLeft, Some(window)) => self.stack_tile(&window, Direction::Left),
            (Action::StackDown, Some(window)) => self.stack_tile(&window, Direction::Down),
            (Action::StackUp, Some(window)) => self.stack_tile(&window, Direction::Up),
            (Action::StackRight, Some(window)) => self.stack_tile(&window, Direction::Right),
            (Action::Unstack, Some(window)) => self.unstack_tile(&window),
            (Action::StackNext, Some(window)) => self.cycle_stack(&window, 1),
            (Action::StackPrevious, Some(window)) => self.cycle_stack(&window, -1),
            (Action::StackMoveNext, Some(window)) => self.move_in_stack(&window, 1),
            (Action::StackMovePrevious, Some(window)) => self.move_in_stack(&window, -1),
            // those of an Área de Trabalho, with no monitor
            (
                Action::NewWorkspace
                | Action::ToggleTiling
                | Action::NextTilingLayout
                | Action::PreviousTilingLayout
                | Action::UnstackAll
                | Action::StackAll
                | Action::ToggleStackNewWindows,
                _,
            ) => {}
            (_, None) => {}
        }
    }

    /// Starts the terminal of the file, or else `$TERMINAL`, or else foot, the one the KoemaOS
    /// ships, or else the first installed terminal by its name.
    fn open_terminal(&self) {
        let terminal = &self.config.shortcuts.terminal;
        if !terminal.is_empty() {
            return spawn_app(
                gio_unix::DesktopAppInfo::new(terminal).map(|app| app.upcast()),
                terminal,
            );
        }
        if let Some(terminal) = std::env::var_os("TERMINAL") {
            return spawn(&terminal.to_string_lossy(), vec![]);
        }
        let first = (gio::AppInfo::all().into_iter())
            .filter(|app| app.should_show() && is_terminal(app))
            .min_by_key(|app| {
                let foot = app.id().is_some_and(|id| id == "foot.desktop");
                (!foot, app.display_name().to_lowercase())
            });
        spawn_app(first, "TerminalEmulator");
    }

    /// Opens the Painel on the list of shortcuts: the one beside Koema Comp's executable, as
    /// [`crate::shell::runs_painel`] knows it, else the `koema-painel` of the `PATH`.
    fn show_shortcuts(&self) {
        let beside = (std::env::current_exe().ok())
            .map(|exe| exe.with_file_name("koema-painel"))
            .filter(|painel| painel.is_file());
        let program = beside.map_or("koema-painel".into(), |painel| {
            painel.to_string_lossy().into_owned()
        });
        spawn(&program, vec!["--pagina".into(), "shortcuts".into()]);
    }

    /// Starts the browser of the file, or else the system's browser for web pages.
    fn open_browser(&self) {
        let browser = &self.config.shortcuts.browser;
        if !browser.is_empty() {
            return spawn_app(
                gio_unix::DesktopAppInfo::new(browser).map(|app| app.upcast()),
                browser,
            );
        }
        let app = gio::AppInfo::default_for_type("x-scheme-handler/https", false);
        spawn_app(app, "x-scheme-handler/https");
    }
}

/// Whether `app` is a terminal: an app of the `TerminalEmulator` category, as the Koema Shell
/// tells them (`koema_shell::pinned::is_terminal`).
fn is_terminal(app: &gio::AppInfo) -> bool {
    (app.downcast_ref::<gio_unix::DesktopAppInfo>())
        .and_then(|app| app.categories())
        .is_some_and(|categories| categories.split(';').any(|c| c == "TerminalEmulator"))
}

/// Starts `app`, named `name` for the message when there is no such app.
fn spawn_app(app: Option<gio::AppInfo>, name: &str) {
    let Some(command) = app.and_then(|app| app.commandline()) else {
        return eprintln!(
            "{}",
            gettext("Koema Comp: o aplicativo {app} não foi encontrado").replace("{app}", name)
        );
    };
    // the field codes stand for files and URLs to open, and there are none
    let line = command.to_string_lossy();
    let words = line
        .split(' ')
        .filter(|word| !matches!(*word, "%f" | "%F" | "%u" | "%U" | "%i" | "%c" | "%k"))
        .collect::<Vec<_>>()
        .join(" ");
    match gio::glib::shell_parse_argv(words.as_str()) {
        Ok(argv) if !argv.is_empty() => spawn(&argv[0].to_string_lossy(), argv[1..].to_vec()),
        _ => eprintln!(
            "{}",
            gettext("Koema Comp: o comando do aplicativo {app} não pôde ser lido").replace("{app}", name)
        ),
    }
}

/// Starts `program` with `args`, and reaps it when it ends.
fn spawn(program: &str, args: Vec<OsString>) {
    match crate::spawn::unblock_signals(Command::new(program).args(args)).spawn() {
        Ok(mut child) => {
            // reaped here so a closed program leaves no zombie behind
            std::thread::spawn(move || child.wait());
        }
        Err(err) => eprintln!(
            "{}",
            failed(
                gettext("Koema Comp: não foi possível abrir {program}: {error}")
                    .replace("{program}", program),
                err
            )
        ),
    }
}
