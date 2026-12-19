// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    path::PathBuf,
    time::{Duration, Instant},
};

use gettextrs::{LocaleCategory, gettext};
use koema_comp::{
    State,
    shell::{RestartPolicy, ShellSupervisor, find_shell},
};
use smithay::reexports::{
    calloop::{
        EventLoop,
        signals::{Signal, Signals},
        timer::{TimeoutAction, Timer},
    },
    wayland_server::Display,
};

const TEXT_DOMAIN: &str = "koema-comp";
// shortcut: fixed system locale dir; take it from the install prefix once packaging exists
const LOCALE_DIR: &str = "/usr/share/locale";
/// How often Koema Comp checks whether the Koema Shell is still running.
// shortcut: polling wakes the loop 5 times a second (one waitid each, no redraw); watch a
// pidfd plus a restart timer instead when idle wake-ups start to matter (on battery)
const SHELL_POLL: Duration = Duration::from_millis(200);
/// How often the session looks at the lock screen and at the idle times.
const SESSION_TICK: Duration = Duration::from_secs(1);
/// How often the login mode checks whether the login screen ended: greetd gives the screen 5
/// seconds after the session starts, and Koema Comp follows within a tenth of one.
const LOGIN_POLL: Duration = Duration::from_millis(100);
/// The most monitors the window is split into: each needs at least a pixel of its width.
// shortcut: a host window resized below this many pixels wide still gets empty slices; clamp
// the count in `winit.rs` if a host ever allows windows that narrow
const MAX_MONITORS: usize = 8;

#[derive(Debug, PartialEq)]
struct Options {
    /// The app started next to the session; `weston-terminal` when not given.
    command: Option<OsString>,
    shell: Shell,
    /// How many monitors side by side the window is split into; the real session ignores it.
    monitors: usize,
    /// The scale chosen for a monitor, by its name.
    scales: HashMap<String, f64>,
    /// `--window` or `--real-session`; otherwise chosen by [`run_mode`].
    mode: Option<RunMode>,
    /// `--lists-for-all-apps`: see [`State::lists_for_all_apps`].
    lists_for_all_apps: bool,
    /// `--screen-pictures-for-all-apps`: see [`State::screen_pictures_for_all_apps`].
    screen_pictures_for_all_apps: bool,
    /// `--login`: Koema Comp only hosts the login screen of `-c` and ends when it does.
    login: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            command: None,
            shell: Shell::default(),
            monitors: 1,
            scales: HashMap::new(),
            mode: None,
            lists_for_all_apps: false,
            screen_pictures_for_all_apps: false,
            login: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RunMode {
    /// A window inside another graphical session.
    Window,
    /// Straight on the graphics card and input devices, from a TTY.
    RealSession,
}

/// Orca, as Koema Comp starts it. On the login screen the greeter user has no home to write to: its
/// state folder stands in for it.
fn screen_reader(login: bool) -> koema_comp::screen_reader::ScreenReader {
    use std::ffi::OsString;
    let state = koema_config::appearance::LOGIN_STATE_DIR;
    let env: Vec<(OsString, OsString)> = match login {
        true => vec![
            ("HOME".into(), state.into()),
            ("XDG_DATA_HOME".into(), format!("{state}/data").into()),
            ("XDG_CONFIG_HOME".into(), format!("{state}/config").into()),
            ("XDG_CACHE_HOME".into(), format!("{state}/cache").into()),
        ],
        false => Vec::new(),
    };
    // speech-dispatcher's name for the language of the system: pt_BR.UTF-8 is pt-BR
    let language = std::env::var("LANG")
        .ok()
        .and_then(|lang| lang.split('.').next().map(|l| l.replace('_', "-")))
        .filter(|l| l.len() >= 2 && l != "C")
        .unwrap_or_else(|| "pt-BR".into());
    koema_comp::screen_reader::ScreenReader::new(
        "/usr/bin/orca".into(),
        vec!["--replace".into()],
        env,
        RestartPolicy::default(),
    )
    .with_farewell(
        "/usr/bin/spd-say".into(),
        vec![
            "-w".into(),
            "-l".into(),
            language.into(),
            gettext("Leitor de tela desativado.").into(),
        ],
    )
}

/// The mode forced by an option or else the one where Koema Comp was started: a window when a
/// graphical session's display is set, the real session otherwise.
fn run_mode(forced: Option<RunMode>, wayland_display: Option<&OsStr>, display: Option<&OsStr>) -> RunMode {
    let set = |var: Option<&OsStr>| var.is_some_and(|value| !value.is_empty());
    forced.unwrap_or(if set(wayland_display) || set(display) {
        RunMode::Window
    } else {
        RunMode::RealSession
    })
}

#[derive(Debug, Default, PartialEq)]
enum Shell {
    /// `koema-shell` next to Koema Comp's executable, or else no shell; never searched in `PATH`.
    #[default]
    Find,
    Path(PathBuf),
    /// `--no-shell`, for development; the tests never start Koema Comp's `main` at all.
    None,
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let option = arg.display().to_string();
        let mut value = || {
            args.next()
                .ok_or_else(|| gettext("{option} precisa de um valor").replace("{option}", &option))
        };
        match arg.to_str() {
            Some("-c" | "--command") => options.command = Some(value()?),
            Some("--shell") => options.shell = Shell::Path(value()?.into()),
            Some("--no-shell") => options.shell = Shell::None,
            Some("--window") => options.mode = Some(RunMode::Window),
            Some("--real-session") => options.mode = Some(RunMode::RealSession),
            Some("--lists-for-all-apps") => options.lists_for_all_apps = true,
            Some("--screen-pictures-for-all-apps") => options.screen_pictures_for_all_apps = true,
            Some("--login") => options.login = true,
            Some("--monitors") => {
                let count = value()?;
                options.monitors = count
                    .to_str()
                    .and_then(|count| count.parse().ok())
                    .filter(|count| (1..=MAX_MONITORS).contains(count))
                    .ok_or_else(|| {
                        gettext("--monitors precisa de um número inteiro de 1 a {max}, não {value}")
                            .replace("{max}", &MAX_MONITORS.to_string())
                            .replace("{value}", &count.display().to_string())
                    })?;
            }
            Some("--scale") => {
                let value = value()?;
                let value = value.to_string_lossy();
                // pt-BR writes 1,5
                let (name, scale) = value
                    .split_once('=')
                    .filter(|(name, _)| !name.is_empty())
                    .and_then(|(name, scale)| Some((name, scale.replace(',', ".").parse().ok()?)))
                    .filter(|&(_, scale)| koema_comp::scale::is_valid(scale))
                    .ok_or_else(|| {
                        gettext(
                            "--scale precisa de MONITOR=ESCALA, com a escala entre 1 e 3 em passos \
                             de 0,25, não {value}",
                        )
                        .replace("{value}", &value)
                    })?;
                options.scales.insert(name.into(), scale);
            }
            _ => return Err(gettext("opção desconhecida: {option}").replace("{option}", &option)),
        }
    }
    if options.login && options.command.is_none() {
        return Err(gettext("--login precisa de -c COMANDO, a tela de login"));
    }
    Ok(options)
}

/// Translates Koema Comp's terminal messages into the user's language.
fn init_gettext() {
    // Only messages and their charset: numbers stay in the C locale for C code that parses
    // them, such as shader compilers.
    // SAFETY: first thing in `main`, before any other thread exists.
    unsafe {
        gettextrs::setlocale(LocaleCategory::LcMessages, "");
        gettextrs::setlocale(LocaleCategory::LcCType, "");
    }
    // SAFETY: first thing in `main`, before any thread exists.
    unsafe { koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR) };
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_gettext();
    let options = parse_args(std::env::args_os().skip(1)).unwrap_or_else(|err| {
        eprintln!(
            "Koema Comp: {err}\n{}",
            gettext(
                "uso: koema-comp [-c COMANDO] [--shell CAMINHO | --no-shell] [--window [--monitors N] \
                 | --real-session] [--scale MONITOR=ESCALA]... [--lists-for-all-apps] \
                 [--screen-pictures-for-all-apps] [--login]\n\
                 --lists-for-all-apps: a lista de janelas e a das Áreas de Trabalho ficam \
                 abertas a todos os aplicativos, não só ao Koema Shell; qualquer aplicativo \
                 pode então trazer a própria janela para a frente, fechar ou minimizar as de \
                 outros e trocar de Área de Trabalho.\n\
                 --screen-pictures-for-all-apps: liga a consulta \"picture\" do canal de consultas, \
                 que grava o próximo quadro da tela num arquivo; qualquer programa do usuário \
                 pode então fotografar a tela, sem aviso, e sem a opção a consulta dá um erro.\n\
                 --login: o modo de tela de login; o COMANDO é a tela de login, inteira em todos os \
                 monitores, sem atalhos (só a troca de TTY), sem Koema Shell, ociosidade e XWayland, \
                 e o Koema Comp termina quando ela termina."
            )
        );
        std::process::exit(2);
    });
    init_logging();
    let mode = run_mode(
        options.mode,
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("DISPLAY").as_deref(),
    );

    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    // `timeout` and `pkill` end Koema Comp as the quit shortcut does, putting back what it changed.
    // Before any thread exists: the signals are blocked only in this one and in those it
    // starts; children get a clean mask from `koema_comp::spawn`.
    event_loop.handle().insert_source(
        Signals::new(&[Signal::SIGTERM, Signal::SIGINT, Signal::SIGHUP])?,
        |_, _, state| state.quit_requested = true,
    )?;

    let display: Display<State> = Display::new()?;

    let mut state = State::new(&display.handle());
    state.set_loop_handle(event_loop.handle());
    state.chosen_scales = options.scales;
    // of the file's arrangement, only the scale applies to the slices of a window
    state.window_mode = mode == RunMode::Window;
    state.login_mode = options.login;
    // before the file is read: its shortcuts are checked for the mode's modifier
    state.set_modifier(match mode {
        RunMode::Window => koema_comp::Modifier::Alt,
        RunMode::RealSession => koema_comp::Modifier::Super,
    });
    state
        .lists_for_all_apps
        .store(options.lists_for_all_apps, std::sync::atomic::Ordering::Relaxed);
    state.screen_pictures_for_all_apps = options.screen_pictures_for_all_apps;
    if options.screen_pictures_for_all_apps {
        eprintln!(
            "{}",
            gettext(
                "Koema Comp: a foto da tela pelo canal de consultas está aberta \
                 (--screen-pictures-for-all-apps): qualquer programa do usuário pode fotografar a tela"
            )
        );
    }
    // ~/.config/koema/koema-comp.toml, read again whenever it is saved; on the login screen, the
    // administrator's of the greeter user's. Its `[accessibility]` the login screen keeps in the
    // folder of its own, which the package makes and the sessions tell their options
    let config_dir = koema_config::dir();
    if options.login || mode == RunMode::RealSession {
        state.login_state_dir = Some(koema_config::appearance::LOGIN_STATE_DIR.into());
    }
    if mode == RunMode::RealSession {
        state.screen_reader = Some(screen_reader(options.login));
    }
    if mode == RunMode::RealSession
        && !options.login
        && let Err(error) = koema_config::koema_comp::rename_old_file(&config_dir)
    {
        eprintln!("Koema Comp: {}: {error}", config_dir.join(koema_config::koema_comp::OLD_FILE).display());
    }
    state.load_config(&config_dir);
    event_loop
        .handle()
        .insert_source(Timer::immediate(), |_, _, state| {
            state.poll_screen_reader(Instant::now());
            TimeoutAction::ToDuration(SHELL_POLL)
        })?;
    state.lock_numlock_as_configured();
    // the login screen has no configuration of the greeter user to follow
    if !options.login
        && let Err(error) = koema_comp::config::watch(&event_loop.handle(), config_dir)
    {
        eprintln!(
            "{}",
            gettext("Koema Comp: a configuração não será lida de novo ao salvar: {error}")
                .replace("{error}", &error.to_string())
        );
    }

    koema_comp::frame::load_title_font();
    let socket_name = koema_comp::init_wayland_listener(display, &mut event_loop);

    let mut after_dispatch: Box<dyn FnMut(&mut State)> = match mode {
        // Koema Comp's own window in the host session
        RunMode::Window => Box::new(koema_comp::winit::init_winit(
            &mut event_loop,
            &mut state,
            options.monitors,
        )?),
        RunMode::RealSession => match koema_comp::tty::init_tty(&mut event_loop, &mut state) {
            Ok(after_dispatch) => Box::new(after_dispatch),
            Err(err) => {
                // the seat and the card are already let go: the TTY is as it was
                eprintln!("Koema Comp: {err}");
                // its Wayland socket file goes away with it
                drop(event_loop);
                std::process::exit(1);
            }
        },
    };

    println!(
        "{}",
        gettext("Koema Comp: socket Wayland {socket}").replace("{socket}", &socket_name.to_string_lossy())
    );

    // Set WAYLAND_DISPLAY to our socket name, so child processes connect to Koema Comp rather
    // than the host compositor
    unsafe { std::env::set_var("WAYLAND_DISPLAY", &socket_name) };
    // the canal de consultas, named after that socket; its file goes away at the end of `main`
    let _query_socket = koema_comp::query::start(&event_loop.handle());

    // X11 apps, through XWayland; its display is known now, before any child starts
    if !options.login {
        state.start_xwayland(event_loop.handle());
    }
    let mut exported_x_display = state.x_display();
    export_x_display(exported_x_display);

    let shell = match options.shell {
        _ if options.login => None,
        Shell::Find => {
            let found = find_shell(&std::env::current_exe()?);
            if found.is_none() {
                eprintln!(
                    "{}",
                    gettext(
                        "Koema Comp: o koema-shell não está na pasta do koema-comp; seguindo sem o \
                         Koema Shell. Compile-o com `cargo build` ou indique o executável com \
                         `--shell CAMINHO`."
                    )
                );
            }
            found
        }
        // a bare name would be searched in PATH by `Command`
        Shell::Path(path) => Some(std::path::absolute(path)?),
        Shell::None => None,
    };
    if let Some(program) = shell {
        // dropped with the event loop at the end of `main`, which ends the shell
        let mut supervisor = ShellSupervisor::new(program.into(), Vec::new(), RestartPolicy::default());
        event_loop
            .handle()
            .insert_source(Timer::immediate(), move |_, _, state| {
                supervisor.poll(Instant::now(), &mut state.display_handle);
                TimeoutAction::ToDuration(SHELL_POLL)
            })?;
    }

    // what can fail before the run is done: the environment is exported only now
    let real_session = mode == RunMode::RealSession && !options.login;
    if real_session {
        // what a Koema Comp that died left of a recording is finished off the loop
        let program = state.recording.program.clone();
        std::thread::spawn(move || koema_comp::recording::recover_leftovers(&program));
    }
    // a TTY session shares the user's D-Bus and systemd with a graphical session that may be
    // running: what Koema Comp changes there is put back however `main` ends, a panic included
    let _restore = real_session
        .then(activation_environment)
        .flatten()
        .map(RestoreActivationEnvironment);
    // declared after `_restore`: the target is stopped first, then the environment put back
    let mut _session_target = None;
    if real_session {
        // on the installed system the session's output is the VT, which nobody reads
        koema_comp::journal::attach(
            std::path::Path::new(koema_comp::journal::JOURNAL_STREAM_SOCKET),
            "koema-comp",
            &[1, 2],
        );
        export_session_environment();
        // the apps of ~/.config/autostart and the user units of graphical-session.target start
        // from here; the guard ends them at quit
        _session_target = start_session_target(&mut systemctl_user).then_some(SessionTarget);
        // the lock screen, the idle times and logind: only where Koema Comp owns the screen, the
        // lock and the suspend
        let pam_files = koema_comp::locker::PAM_FILES.map(std::path::Path::new);
        let locker =
            koema_comp::locker::find_locker(&std::env::current_exe()?, std::env::var_os("PATH"), &pam_files);
        if locker.is_none() {
            eprintln!(
                "{}",
                gettext(
                    "Koema Comp: sem o koema-lock (ao lado do koema-comp ou no PATH) e o arquivo do PAM \
                     (/etc/pam.d/koema-lock); a sessão segue sem bloqueio, sem apagar a tela nem \
                     suspender por ociosidade."
                )
            );
        }
        state.set_locker(locker);
        state.start_logind(None);
        state.start_screensaver(None);
        event_loop
            .handle()
            .insert_source(Timer::immediate(), |_, _, state| {
                state.tick_session(Instant::now());
                TimeoutAction::ToDuration(SESSION_TICK)
            })?;
    }

    // the app given with `-c`, started next to the session
    let client = spawn_client(options.command);
    // the login screen is Koema Comp's reason to run: greetd waits for it to end, then for Koema Comp
    let client_status = std::rc::Rc::new(std::cell::Cell::new(None));
    if let (true, Some(mut client)) = (options.login, client) {
        let status = client_status.clone();
        event_loop
            .handle()
            .insert_source(Timer::immediate(), move |_, _, state| {
                match exit_code(&mut client) {
                    Some(code) => {
                        status.set(Some(code));
                        state.quit_requested = true;
                        TimeoutAction::Drop
                    }
                    None => TimeoutAction::ToDuration(LOGIN_POLL),
                }
            })?;
    }

    let signal = event_loop.get_signal();
    event_loop.run(None, &mut state, move |state| {
        after_dispatch(state);
        // a restarted XWayland may have another display
        if state.x_display() != exported_x_display {
            exported_x_display = state.x_display();
            export_x_display(exported_x_display);
            if real_session {
                export_session_environment();
            }
        }
        if state.quit_requested {
            signal.stop();
        }
    })?;
    // a recording under way ends here with its file whole, for a moment at most
    state.finish_recordings(std::time::Duration::from_secs(15));
    // a login screen that failed is Koema Comp's failure too, for greetd's log
    match client_status.get() {
        Some(code) if code != 0 => Err(
            gettext("Koema Comp: a tela de login terminou com o código {code}")
                .replace("{code}", &code.to_string())
                .into(),
        ),
        _ => Ok(()),
    }
}

/// The activation environments as they were before Koema Comp changed them (see
/// [`activation_environment`]), put back when this is dropped.
struct RestoreActivationEnvironment(String);

impl Drop for RestoreActivationEnvironment {
    fn drop(&mut self) {
        update_activation_environment(&restored_environment(&self.0));
    }
}

/// The user unit that binds `graphical-session.target` (which refuses a manual start) and pulls
/// in the XDG autostart; shipped by the koema-comp package.
const SESSION_TARGET: &str = "koema-session.target";

/// `systemctl --user <args>`: whether it succeeded, `None` when it cannot be run (no systemd).
fn systemctl_user(args: &[&str]) -> Option<bool> {
    let status = std::process::Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .ok()?;
    Some(status.success())
}

/// Starts [`SESSION_TARGET`] without waiting for its units (`--no-block`), unless a graphical
/// session of this user is already up: the one Koema Comp would share with, and later stop. A
/// failure is one line in the log, never fatal. Returns whether it was started.
fn start_session_target(systemctl: &mut dyn FnMut(&[&str]) -> Option<bool>) -> bool {
    if systemctl(&["is-active", "--quiet", "graphical-session.target"]) == Some(true) {
        eprintln!(
            "{}",
            gettext("Koema Comp: já há uma sessão gráfica ativa neste usuário; o autostart é dela.")
        );
        return false;
    }
    let started = systemctl(&["--no-block", "start", SESSION_TARGET]) == Some(true);
    if !started {
        eprintln!(
            "{}",
            gettext("Koema Comp: não consegui iniciar o koema-session.target; a sessão segue sem autostart.")
        );
    }
    started
}

/// Ends [`SESSION_TARGET`] when dropped, and with it what the autostart opened.
struct SessionTarget;

impl Drop for SessionTarget {
    fn drop(&mut self) {
        stop_session_target(&mut systemctl_user);
    }
}

fn stop_session_target(systemctl: &mut dyn FnMut(&[&str]) -> Option<bool>) {
    if systemctl(&["--no-block", "stop", SESSION_TARGET]) != Some(true) {
        eprintln!(
            "{}",
            gettext("Koema Comp: não consegui encerrar o koema-session.target.")
        );
    }
}

fn init_logging() {
    if let Ok(env_filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt().with_env_filter(env_filter).init();
    } else {
        tracing_subscriber::fmt().init();
    }
}

/// What the real session sets for apps besides `WAYLAND_DISPLAY`.
const SESSION_ENVIRONMENT: &[(&str, &str)] =
    &[("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "Koema")];

/// How a Qt 6 app learns that the session is dark: in a desktop it does not know, Qt asks nobody and opens light.
/// The plugin comes with Qt itself and reads the settings portal, as GTK apps do. A value the user set stays.
const QT_THEME: (&str, &str) = ("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");

/// What the real session hands to the activation environments.
const EXPORTED: [&str; 6] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    QT_THEME.0,
    "KOEMA_COMP_SOCKET",
];

/// A variable of the activation environments, `None` when it has no value.
type Variable = (&'static str, Option<String>);

/// Sets the session's variables for Koema Comp's children and hands them, with `WAYLAND_DISPLAY`
/// and `DISPLAY` (cleared while there is no XWayland), to the D-Bus and user systemd
/// activation environments, if those exist, for the apps they start. Never in the window mode:
/// the host session's apps would open in Koema Comp.
fn export_session_environment() {
    let qt_theme = std::env::var_os(QT_THEME.0).is_none().then_some(&QT_THEME);
    for &(name, value) in SESSION_ENVIRONMENT.iter().chain(qt_theme) {
        // runs on the main thread, as the WAYLAND_DISPLAY one does
        unsafe { std::env::set_var(name, value) };
    }
    update_activation_environment(&EXPORTED.map(|name| (name, std::env::var(name).ok())));
}

/// The activation environments as `systemctl --user show-environment` prints them, if it can:
/// read before Koema Comp changes them, to be put back at quit.
fn activation_environment() -> Option<String> {
    let output = std::process::Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What the activation environments go back to at quit: each variable Koema Comp exported with the
/// value it had in `before` (see [`activation_environment`]), or none when it had none there.
fn restored_environment(before: &str) -> Vec<Variable> {
    EXPORTED
        .iter()
        .map(|&name| {
            // shortcut: a value systemd quotes (`$'…'`, for spaces or quotes) comes back as printed;
            // unquote it if one of these variables ever needs such a value
            let value = before
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
            (name, value.map(String::from))
        })
        .collect()
}

/// The arguments for `dbus-update-activation-environment`, and the names for
/// `systemctl --user unset-environment`: D-Bus cannot unset a variable, so one with no value
/// is set empty there, which apps take as unset, and unset in systemd.
fn activation_arguments(variables: &[Variable]) -> (Vec<String>, Vec<&'static str>) {
    let set = variables
        .iter()
        .map(|(name, value)| format!("{name}={}", value.as_deref().unwrap_or_default()))
        .collect();
    let unset = variables
        .iter()
        .filter(|(_, value)| value.is_none())
        .map(|&(name, _)| name)
        .collect();
    (set, unset)
}

/// Hands `variables` to the D-Bus and user systemd activation environments, waiting for each
/// tool, so updates happen in order and leave no zombie.
fn update_activation_environment(variables: &[Variable]) {
    let (set, unset) = activation_arguments(variables);
    // a missing tool or bus only means nothing there to tell
    let _ = std::process::Command::new("dbus-update-activation-environment")
        .arg("--systemd")
        .args(set)
        .status();
    if !unset.is_empty() {
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "unset-environment"])
            .args(unset)
            .status();
    }
}

/// Points `DISPLAY` at Koema Comp's XWayland for the children started from now on, or unsets it
/// while there is none, so they never reach the host session's X11 display.
fn export_x_display(display: Option<u32>) {
    // runs on the main thread, as the WAYLAND_DISPLAY one does
    match display {
        Some(number) => unsafe { std::env::set_var("DISPLAY", format!(":{number}")) },
        None => unsafe { std::env::remove_var("DISPLAY") },
    }
}

fn spawn_client(command: Option<OsString>) -> Option<std::process::Child> {
    let command = command.unwrap_or_else(|| "weston-terminal".into());
    koema_comp::spawn::unblock_signals(&mut std::process::Command::new(command))
        .spawn()
        .ok()
}

/// The exit code of `client` once it has ended (128 plus the signal that killed it), `None`
/// while it runs.
fn exit_code(client: &mut std::process::Child) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    // an error waiting is read as still running; the next poll asks again
    let status = client.try_wait().ok().flatten()?;
    Some(
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        parse_args(args.iter().map(OsString::from))
    }

    #[test]
    fn without_options_the_shell_is_found_and_started() {
        let options = parse(&[]).unwrap();
        assert_eq!(options.shell, Shell::Find);
        assert_eq!(options.command, None);
    }

    #[test]
    fn the_shell_can_be_left_out_or_given_explicitly() {
        let no_shell = parse(&["-c", "konsole", "--no-shell"]).unwrap();
        assert_eq!(no_shell.command, Some("konsole".into()));
        assert_eq!(no_shell.shell, Shell::None);

        let explicit = parse(&["--shell", "/opt/koema/koema-shell"]).unwrap();
        assert_eq!(explicit.shell, Shell::Path("/opt/koema/koema-shell".into()));
    }

    #[test]
    fn the_lists_are_the_shells_unless_opened_to_all_apps() {
        assert!(!parse(&[]).unwrap().lists_for_all_apps);
        assert!(parse(&["--lists-for-all-apps"]).unwrap().lists_for_all_apps);
    }

    #[test]
    fn the_screen_picture_query_is_off_unless_the_option_turns_it_on() {
        assert!(!parse(&[]).unwrap().screen_pictures_for_all_apps);
        assert!(
            parse(&["--screen-pictures-for-all-apps"])
                .unwrap()
                .screen_pictures_for_all_apps
        );
    }

    #[test]
    fn unknown_or_incomplete_options_are_errors() {
        assert!(parse(&["--frobnicate"]).is_err());
        assert!(parse(&["-c"]).is_err());
        assert!(parse(&["--shell"]).is_err());
        assert!(parse(&["--monitors"]).is_err());
    }

    #[test]
    fn the_login_mode_needs_the_login_screen_to_run() {
        assert!(!parse(&[]).unwrap().login);
        assert!(parse(&["--login", "-c", "koema-login"]).unwrap().login);
        assert!(parse(&["--login"]).is_err());
    }

    #[test]
    fn the_login_screen_ending_gives_its_exit_code() {
        let run = |script: &str| {
            let mut client = std::process::Command::new("sh")
                .args(["-c", script])
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(code) = exit_code(&mut client) {
                    return code;
                }
                assert!(Instant::now() < deadline, "the child did not end");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert_eq!(run("exit 0"), 0);
        assert_eq!(run("exit 3"), 3);
        assert_eq!(run("kill -9 $$"), 128 + 9);
        let mut running = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        assert_eq!(exit_code(&mut running), None);
        running.kill().unwrap();
        running.wait().unwrap();
    }

    #[test]
    fn the_window_shows_one_monitor_or_as_many_as_asked() {
        assert_eq!(parse(&[]).unwrap().monitors, 1);
        assert_eq!(parse(&["--monitors", "3"]).unwrap().monitors, 3);
        assert_eq!(parse(&["--monitors", "8"]).unwrap().monitors, 8);
        // more would leave a narrow window slices of no pixel, which Koema Comp cannot draw
        for wrong in ["0", "-1", "two", "", "9", "5000"] {
            assert!(parse(&["--monitors", wrong]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_scale_of_each_monitor_can_be_chosen_by_its_name() {
        assert!(parse(&[]).unwrap().scales.is_empty());
        let options = parse(&["--scale", "winit-0=1.5", "--scale", "winit-1=2,25"]).unwrap();
        assert_eq!(
            options.scales,
            HashMap::from([("winit-0".into(), 1.5), ("winit-1".into(), 2.25)])
        );
        for wrong in [
            "winit-0",
            "=1.5",
            "winit-0=",
            "winit-0=0.5",
            "winit-0=3.25",
            "winit-0=1.3",
        ] {
            assert!(parse(&["--scale", wrong]).is_err(), "{wrong}");
        }
        assert!(parse(&["--scale"]).is_err());
    }

    #[test]
    fn at_quit_each_exported_variable_gets_back_its_value_from_before_or_none() {
        let before = "HOME=/home/ana\nDISPLAY=:0\nXDG_CURRENT_DESKTOP=KDE\nWAYLAND_DISPLAY_X=no\n\
                      KOEMA_COMP_SOCKET=/run/user/1000/koema-comp.wayland-1.7.sock\n";
        assert_eq!(
            restored_environment(before),
            [
                ("WAYLAND_DISPLAY", None),
                ("DISPLAY", Some(":0".into())),
                ("XDG_SESSION_TYPE", None),
                ("XDG_CURRENT_DESKTOP", Some("KDE".into())),
                ("QT_QPA_PLATFORMTHEME", None),
                // the canal de consultas of a Koema Comp that runs in that session
                (
                    "KOEMA_COMP_SOCKET",
                    Some("/run/user/1000/koema-comp.wayland-1.7.sock".into())
                ),
            ]
        );
        assert!(restored_environment("").iter().all(|(_, value)| value.is_none()));
    }

    #[test]
    fn a_variable_without_a_value_is_set_empty_for_d_bus_and_unset_in_systemd() {
        let (set, unset) =
            activation_arguments(&[("WAYLAND_DISPLAY", Some("wayland-1".into())), ("DISPLAY", None)]);
        assert_eq!(set, ["WAYLAND_DISPLAY=wayland-1", "DISPLAY="]);
        assert_eq!(unset, ["DISPLAY"]);
    }

    /// A `systemctl --user` that records its arguments and answers from `answers` in order.
    fn recording<'a>(
        calls: &'a mut Vec<Vec<String>>,
        mut answers: Vec<Option<bool>>,
    ) -> impl FnMut(&[&str]) -> Option<bool> + 'a {
        move |args| {
            calls.push(args.iter().map(|a| a.to_string()).collect());
            answers.remove(0)
        }
    }

    #[test]
    fn the_session_target_is_started_without_waiting_and_only_if_no_graphical_session_is_up() {
        let mut calls = Vec::new();
        assert!(start_session_target(&mut recording(
            &mut calls,
            vec![Some(false), Some(true)]
        )));
        assert_eq!(
            calls,
            [
                ["is-active", "--quiet", "graphical-session.target"].as_slice(),
                ["--no-block", "start", "koema-session.target"].as_slice()
            ]
        );

        // another graphical session: nothing started, so nothing for Koema Comp to stop
        let mut calls = Vec::new();
        assert!(!start_session_target(&mut recording(
            &mut calls,
            vec![Some(true)]
        )));
        assert_eq!(calls.len(), 1);
    }

    #[test]
    fn without_a_user_manager_the_session_target_just_does_not_start() {
        let mut calls = Vec::new();
        assert!(!start_session_target(&mut recording(
            &mut calls,
            vec![None, None]
        )));
        let mut calls = Vec::new();
        assert!(!start_session_target(&mut recording(
            &mut calls,
            vec![Some(false), Some(false)]
        )));
    }

    #[test]
    fn at_quit_the_session_target_is_stopped_without_waiting() {
        let mut calls = Vec::new();
        stop_session_target(&mut recording(&mut calls, vec![Some(true)]));
        assert_eq!(calls, [["--no-block", "stop", "koema-session.target"].as_slice()]);
    }

    fn mode(args: &[&str], wayland_display: Option<&str>, display: Option<&str>) -> RunMode {
        let options = parse(args).unwrap();
        run_mode(
            options.mode,
            wayland_display.map(OsStr::new),
            display.map(OsStr::new),
        )
    }

    #[test]
    fn inside_a_graphical_session_koema_comp_is_a_window_and_on_a_tty_the_real_session() {
        assert_eq!(mode(&[], Some("wayland-0"), None), RunMode::Window);
        assert_eq!(mode(&[], None, Some(":0")), RunMode::Window);
        assert_eq!(mode(&[], Some("wayland-0"), Some(":0")), RunMode::Window);
        assert_eq!(mode(&[], None, None), RunMode::RealSession);
        assert_eq!(
            mode(&[], Some(""), Some("")),
            RunMode::RealSession,
            "set but empty"
        );
    }

    #[test]
    fn an_option_forces_either_mode() {
        assert_eq!(
            mode(&["--real-session"], Some("wayland-0"), Some(":0")),
            RunMode::RealSession
        );
        assert_eq!(mode(&["--window"], None, None), RunMode::Window);
        assert_eq!(
            mode(&["--window", "--monitors", "2"], None, None),
            RunMode::Window
        );
        assert_eq!(
            mode(&["--window", "--real-session"], None, Some(":0")),
            RunMode::RealSession,
            "the last one wins"
        );
    }
}
