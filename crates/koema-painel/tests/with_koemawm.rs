//! The real Painel de Configurações against a headless koemaWM running in the test thread,
//! driven by the keyboard alone and seen by the files it writes and by koemaWM's own state:
//! every page walked and one option changed on each, and what of
//! the Teclado, layout and Atalhos scenes reaches a file. As in the Koema Shell's
//! own tests (`crates/koema-shell/tests/with_koemawm.rs`), no monitor, GPU or user session is
//! involved: the Painel gets no `WAYLAND_DISPLAY`, `DISPLAY` or session bus, and `--config-dir`
//! points it at a folder of the test, never the user's `~/.config/koema/`. What the Painel
//! shows is not seen here.

use std::{
    os::{
        fd::OwnedFd,
        unix::{
            fs::DirBuilderExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use koemawm::{BTN_LEFT, ClientState, State, focus::KeyboardFocusTarget, query::Connection};

mod seen;
use seen::Seen;
// a fake AccountsService on the test's own system bus, and a fake `passwd` the Painel always runs
// instead of the real one (`KOEMA_PASSWD`)
#[allow(dead_code)]
#[path = "../../koema-shell/tests/fake_passwd/mod.rs"]
mod fake_passwd;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_accounts/mod.rs"]
mod private_accounts;
// a fake of the automatic login's root helper, and the greetd file of the test's own folder
#[allow(dead_code)]
#[path = "../../koema-shell/tests/fake_autologin/mod.rs"]
mod fake_autologin;
// a fake NetworkManager on the test's own system bus, as the shell's tests have one
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bluez/mod.rs"]
mod private_bluez;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_cups/mod.rs"]
mod private_cups;

#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_cupshelper/mod.rs"]
mod private_cupshelper;
#[allow(dead_code)]
mod private_locale1;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_logind/mod.rs"]
mod private_logind;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_nm/mod.rs"]
mod private_nm;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_packagekit/mod.rs"]
mod private_packagekit;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_power/mod.rs"]
mod private_power;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_sound/mod.rs"]
mod private_sound;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_timedate/mod.rs"]
mod private_timedate;
// the shell's pictures of a headless koemaWM, for the #[ignore]d picture test
#[allow(dead_code)] // the frame after frame Screen is for the shell's tests
#[path = "../../koema-shell/tests/camera/mod.rs"]
mod camera;
use smithay::{
    backend::input::{ButtonState, InputTime, KeyState},
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::wayland_server::Display,
    utils::Transform,
};

/// Generous: a cold GTK start on a loaded machine can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The name of the Painel's search of every option.
const SEARCH: &str = "Buscar uma opção";

// evdev codes
const ESC: u32 = 1;
const BACKSPACE: u32 = 14;
const Q: u32 = 16;
const T: u32 = 20;
const KEY_1: u32 = 2;
const TAB: u32 = 15;
const CTRL: u32 = 29;
const F: u32 = 33;
const A: u32 = 30;
const SHIFT: u32 = 42;
const ALT: u32 = 56;
const ENTER: u32 = 28;
const SPACE: u32 = 57;
const HOME: u32 = 102;
const UP: u32 = 103;
const LEFT: u32 = 105;
const RIGHT: u32 = 106;
const END: u32 = 107;
const DOWN: u32 = 108;

struct Koemawm {
    display: Display<State>,
    state: State,
    outputs: Vec<Output>,
    millis: u32,
}

impl Koemawm {
    fn new() -> Self {
        let display = Display::<State>::new().unwrap();
        let mut state = State::new(&display.handle());
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Headless".into(),
            serial_number: "1".into(),
        };
        let mode = Mode {
            size: (1920, 1080).into(),
            refresh: 60_000,
        };
        let output = state.add_output("headless-1".into(), properties, mode, Transform::Normal);
        Self {
            display,
            state,
            outputs: vec![output],
            millis: 0,
        }
    }

    /// One turn of koemaWM's loop, each a drawn frame, so the Painel keeps committing.
    fn turn(&mut self, painel: &mut Painel) {
        painel.poll(&mut self.state);
        self.state.dispatch_clients(&mut self.display).unwrap();
        self.state.after_dispatch();
        for output in &self.outputs {
            self.state.send_frame_callbacks(output, true, Instant::now());
        }
        self.display.flush_clients().unwrap();
    }

    /// Runs koemaWM until `done`, failing after [`TIMEOUT`] with `what` and the Painel's log.
    fn run_until(
        &mut self,
        painel: &mut Painel,
        log: &Path,
        what: &str,
        mut done: impl FnMut(&Self) -> bool,
    ) {
        let deadline = Instant::now() + TIMEOUT;
        while !done(self) {
            self.turn(painel);
            assert!(
                Instant::now() < deadline && painel.ended.is_none(),
                "{what}: not within {TIMEOUT:?}; Painel {:?}, its log:\n{}",
                painel.ended,
                std::fs::read_to_string(log).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }

    fn time(&mut self) -> InputTime {
        self.millis += 100;
        InputTime::from_millis(self.millis)
    }

    /// Presses and lets go of a key, each sent to the Painel before the next.
    fn type_key(&mut self, painel: &mut Painel, evdev_code: u32) {
        self.chord(painel, &[evdev_code]);
    }

    /// Holds `evdev_codes` down in order, then lets them go.
    fn chord(&mut self, painel: &mut Painel, evdev_codes: &[u32]) {
        // xkb keycodes are evdev codes + 8
        let keys = evdev_codes
            .iter()
            .map(|code| (Keycode::new(code + 8), KeyState::Pressed));
        let up = evdev_codes
            .iter()
            .rev()
            .map(|code| (Keycode::new(code + 8), KeyState::Released));
        for (keycode, state) in keys.chain(up).collect::<Vec<_>>() {
            let time = self.time();
            self.state.key(keycode, state, time);
            self.wait(painel, Duration::from_millis(20));
        }
    }

    /// Runs koemaWM for `long`.
    fn wait(&mut self, painel: &mut Painel, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.turn(painel);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Types `text`, lower-case letters, digits, spaces, dots, slashes, hyphens and colons of a US
    /// keyboard only.
    fn type_text(&mut self, painel: &mut Painel, text: &str) {
        for letter in text.chars() {
            if letter == ' ' {
                self.type_key(painel, SPACE);
                continue;
            }
            if letter == '.' || letter == '/' {
                self.type_key(painel, if letter == '.' { 52 } else { 53 });
                continue;
            }
            if let Some(digit) = letter.to_digit(10) {
                self.type_key(painel, if digit == 0 { 11 } else { 1 + digit });
                continue;
            }
            if letter == '-' {
                self.type_key(painel, 12);
                continue;
            }
            if letter == ':' {
                self.chord(painel, &[SHIFT, 39]);
                continue;
            }
            let (row, first) = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
                .into_iter()
                .find(|(row, _)| row.contains(letter))
                .expect("a lower-case letter");
            self.type_key(painel, first + row.find(letter).unwrap() as u32);
        }
    }

    fn a_window_has_the_keyboard(&self) -> bool {
        let focus = self.state.seat.get_keyboard().unwrap().current_focus();
        matches!(focus, Some(KeyboardFocusTarget::Window(_)))
    }

    /// The Painel maximised, in the window mode, then on a monitor 700 px wide, which a
    /// maximised window follows: narrow enough for the Painel's sidebar of icons only.
    fn narrow(&mut self, painel: &mut Painel) {
        self.chord(painel, &[ALT, UP]);
        self.settle(painel, "Alt+Up maximises", |k| {
            k.state
                .focused_window()
                .is_some_and(|window| window.is_maximized())
        });
        let output = self.outputs[0].clone();
        self.state.resize_output(&output, (700, 1080).into());
        // the Painel's window as wide as the monitor once it drew itself so
        self.settle(painel, "the window as narrow as the monitor", |k| {
            (k.state.space.elements().next()).is_some_and(|window| window.geometry().size.w <= 700)
        });
    }

    /// Runs koemaWM until `done`, failing after [`TIMEOUT`] with `what`.
    fn settle(&mut self, painel: &mut Painel, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !done(self) {
            let window = self.state.space.elements().next().map(|window| window.geometry());
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}; the window at {window:?}"
            );
            self.wait(painel, Duration::from_millis(50));
        }
    }
}

/// The real Painel, started by the test and ended with it, and the canal de consultas it asks
/// koemaWM on when it runs inside koemaWM.
struct Painel {
    child: Child,
    /// How it ended: a Painel that ends is the failure.
    ended: Option<ExitStatus>,
    socket: Option<UnixListener>,
    asking: Vec<Connection>,
}

impl Painel {
    /// Notices that the Painel ended, and answers what it asked koemaWM.
    fn poll(&mut self, state: &mut State) {
        if self.ended.is_none() {
            self.ended = self.child.try_wait().unwrap();
        }
        while let Some(Ok((stream, _))) = self.socket.as_ref().map(UnixListener::accept) {
            self.asking.push(Connection::new(stream).unwrap());
        }
        self.asking.retain_mut(|asking| asking.readable(state));
    }

    /// How many of its questions to koemaWM the Painel gave up waiting for: the connections it
    /// closed with no answer, taken here; one still waiting is closed too, unanswered. Seen
    /// without asking the Painel what it shows, which it would answer only after giving up.
    fn given_up(&mut self) -> usize {
        let mut given_up = 0;
        while let Some(Ok((mut stream, _))) = self.socket.as_ref().map(UnixListener::accept) {
            stream.set_nonblocking(true).unwrap();
            // the questions, then the end of a closed connection; no end yet on a waiting one
            if std::io::Read::read_to_end(&mut stream, &mut Vec::new()).is_ok() {
                given_up += 1;
            }
        }
        given_up
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The real Painel on `config`, through `env` so that it gets only the environment set here,
/// as the Shell's tests start the real shell; its stderr goes to `log`. Its connection is one
/// koemaWM took for the Painel's executable, as `koemawm/tests/common/shortcuts_inhibit.rs`
/// makes one: it may have the keys of the shortcuts while it records. `inside` koemaWM it has
/// the canal de consultas, which says the window mode; without it the Painel runs as outside
/// koemaWM, where no option is dimmed for the window mode.
fn painel(
    koemawm: &mut Koemawm,
    runtime_dir: &Path,
    config: &Path,
    log: &Path,
    inside: bool,
    seen: Option<&Seen>,
) -> Painel {
    let (server_end, client_end) = UnixStream::pair().unwrap();
    let data = ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    };
    let dh = &mut koemawm.state.display_handle;
    dh.insert_client(server_end, Arc::new(data)).unwrap();
    let mut args: Vec<String> = ["WAYLAND_DISPLAY", "DISPLAY", "GDK_BACKEND", "GSK_RENDERER"]
        .iter()
        .flat_map(|var| ["-u".to_owned(), var.to_string()])
        .collect();
    if !inside {
        args.extend(["-u".to_owned(), "KOEMAWM_SOCKET".to_owned()]);
    }
    // the connection is the Painel's standard input: the one descriptor a Command hands down
    // without unsafe code
    args.push("WAYLAND_SOCKET=0".to_owned());
    let socket = inside.then(|| {
        let path = runtime_dir.join("koemawm.sock");
        let socket = UnixListener::bind(&path).unwrap();
        socket.set_nonblocking(true).unwrap();
        args.push(format!("KOEMAWM_SOCKET={}", path.display()));
        socket
    });
    args.push(format!("XDG_RUNTIME_DIR={}", runtime_dir.display()));
    // an address that leads nowhere: never the user's session bus
    args.push(format!(
        "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
        runtime_dir.join("no-bus").display()
    ));
    // nor the machine's system bus (its NetworkManager): the bus of this runtime folder, which
    // the test starts (`Bus::system`) or nowhere
    args.push(format!(
        "DBUS_SYSTEM_BUS_ADDRESS={}",
        seen::private_bus::system_address(runtime_dir)
    ));
    // nor the machine's Bluetooth radio: a file of this runtime folder stands for /dev/rfkill
    args.push(format!("KOEMA_RFKILL={}", runtime_dir.join("rfkill").display()));
    // the fake `passwd` of this runtime folder, always: no test may run the machine's own
    args.push(format!(
        "KOEMA_PASSWD={}",
        fake_passwd::install(runtime_dir).display()
    ));
    // the automatic login: the fake helper of this runtime folder, never `pkexec`, and a greetd
    // file of this folder (none, unless the test writes it): never the machine's
    args.push(format!(
        "KOEMA_AUTOLOGIN_HELPER={}",
        fake_autologin::install(runtime_dir).display()
    ));
    args.push(format!(
        "KOEMA_GREETD_CONFIG={}",
        fake_autologin::config(runtime_dir).display()
    ));
    // the pacman.conf of this runtime folder (none, unless the test writes it): never the machine's
    args.push(format!(
        "KOEMA_PACMAN_CONF={}",
        runtime_dir.join("pacman.conf").display()
    ));
    // CUPS' socket of this runtime folder (nothing on it, unless the test starts the fake): never
    // the machine's CUPS
    args.push(format!(
        "KOEMA_CUPS_SOCKET={}",
        runtime_dir.join("cups.sock").display()
    ));
    // the Sobre page reads this folder for `/` (none, unless the test writes it): never the machine's
    args.push(format!(
        "KOEMA_SOBRE_ROOT={}",
        runtime_dir.join("sobre").display()
    ));
    // the private sound server of this runtime folder, started by the test or nowhere: never
    // the user's sound
    let runtime = runtime_dir.file_name().unwrap().to_str().unwrap();
    args.push(format!("PULSE_SERVER={}", private_sound::address(runtime)));
    args.push(format!(
        "XDG_CONFIG_HOME={}",
        runtime_dir.join("config").display()
    ));
    args.push(format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()));
    // the Aplicativos padrão page reads the apps of the data folders and the system's defaults:
    // none of this machine's, a private `share` (only where a test makes one) and no `/etc/xdg`
    let share = runtime_dir.join("share");
    if share.is_dir() {
        args.push(format!("XDG_DATA_DIRS={}", share.display()));
    }
    args.push(format!(
        "XDG_CONFIG_DIRS={}",
        runtime_dir.join("config-dirs").display()
    ));
    // nor the user's home, caches or state
    let home = runtime_dir.join("home");
    args.push(format!("HOME={}", home.display()));
    // one cache for every test, kept warm: a cold shader cache slows each start
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    args.push(format!("XDG_CACHE_HOME={}", cache.display()));
    args.push(format!("XDG_STATE_HOME={}", home.join(".local/state").display()));
    // the registry of XKB by its own names, whatever the language of the machine: the Painel's
    // own texts are Portuguese in the source
    args.push("LC_ALL=C.UTF-8".to_owned());
    // how long it waits for an answer to "Manter esta configuração?", where a test writes it: the
    // 15 s of the real session can run out under load before the test looks at the question
    if let Ok(secs) = std::fs::read_to_string(runtime_dir.join("confirmation-secs")) {
        args.push(format!("KOEMA_CONFIRMATION_SECS={}", secs.trim()));
    }
    // what it shows is read only by a test that has a bus for it
    match seen {
        Some(seen) => {
            args.push("GTK_A11Y=atspi".to_owned());
            args.push(format!("AT_SPI_BUS_ADDRESS={}", seen.address()));
        }
        None => args.push("GTK_A11Y=none".to_owned()),
    }
    args.push("GSETTINGS_BACKEND=memory".to_owned());
    // a test that runs outside the Koema's session (the window mode) writes its desktop here
    let desktop = std::fs::read_to_string(runtime_dir.join("desktop")).unwrap_or("Koema".to_owned());
    args.push(format!("XDG_CURRENT_DESKTOP={}", desktop.trim()));
    // the English catalogues a test built (see `english_locale`): the Painel in English
    if let Ok(dir) = std::fs::read_to_string(runtime_dir.join("english-locale")) {
        args.push(format!("KOEMA_LOCALE_DIR={}", dir.trim()));
        // the language of the process: English unless the test says another
        let lc_all = std::fs::read_to_string(runtime_dir.join("locale-lc-all"));
        args.push(format!(
            "LC_ALL={}",
            lc_all.as_deref().unwrap_or("en_US.UTF-8").trim()
        ));
    }
    // what a test wants the Painel started with besides the folder (word by word, unquoted)
    let extra = std::fs::read_to_string(runtime_dir.join("painel-args")).unwrap_or_default();
    args.push(format!("KOEMA_PAINEL_ARGS={}", extra.trim()));
    args.push("sh".to_owned());
    args.push("-c".to_owned());
    args.push(r#"exec "$0" --config-dir "$1" $KOEMA_PAINEL_ARGS 2>"$2""#.to_owned());
    args.push(env!("CARGO_BIN_EXE_koema-painel").to_owned());
    args.push(config.display().to_string());
    args.push(log.display().to_string());
    let child = Command::new("env")
        .args(args)
        .stdin(Stdio::from(OwnedFd::from(client_end)))
        .spawn()
        .unwrap();
    Painel {
        child,
        ended: None,
        socket,
        asking: Vec::new(),
    }
}

/// [`painel`], for a test whose own Painel has that name.
fn painel_process(
    koemawm: &mut Koemawm,
    runtime_dir: &Path,
    config: &Path,
    log: &Path,
    inside: bool,
    seen: Option<&Seen>,
) -> Painel {
    painel(koemawm, runtime_dir, config, log, inside, seen)
}

/// `name` none of the shell's tests uses: they share Cargo's test directory, and each run
/// empties the folder of its name first.
fn runtime_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    dir
}

/// The text of `config`'s three files.
fn files(config: &Path) -> [String; 3] {
    ["appearance.toml", "shell.toml", "koemawm.toml"]
        .map(|file| std::fs::read_to_string(config.join(file)).unwrap_or_default())
}

#[test]
fn every_page_is_walked_and_changed_from_the_keyboard_without_an_error() {
    let runtime_dir = runtime_dir("painel-todas");
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    let log = runtime_dir.join("painel.log");
    let mut koemawm = Koemawm::new();
    let mut painel = painel(&mut koemawm, &runtime_dir, &config, &log, false, None);
    koemawm.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    // its pages built and drawn
    koemawm.wait(&mut painel, Duration::from_secs(2));

    // each page by the search, which selects it in the sidebar too, then a key on the control
    // the search led to; never a button that opens something (a file, the Temas' folder, the
    // image or colour dialog)
    // (the arrows move between the cards, Shift+Tab inside one)
    let steps: [(&str, &[&[u32]]); 11] = [
        ("claro ou escuro", &[&[SHIFT, TAB], &[SPACE]]),
        ("estilo calendario", &[&[TAB], &[SPACE]]),
        ("relogio", &[&[SPACE], &[DOWN], &[ENTER]]),
        ("forca do desfoque", &[&[HOME]]),
        ("atraso da repeticao", &[&[END]]),
        ("rolagem natural do mouse", &[&[SPACE]]),
        ("apertar e soltar super", &[&[SPACE]]),
        ("sombra das janelas", &[&[SPACE]]),
        ("largura da borda", &[&[END]]),
        ("qualidade dos efeitos", &[&[RIGHT], &[SPACE]]),
        ("animacoes ligadas", &[&[SPACE]]),
    ];
    for (search, keys) in steps {
        let before = files(&config);
        koemawm.chord(&mut painel, &[CTRL, F]);
        koemawm.type_text(&mut painel, search);
        koemawm.type_key(&mut painel, ENTER);
        for &chord in keys {
            // the control a moment to take the keyboard, or its popup to open
            koemawm.wait(&mut painel, Duration::from_millis(300));
            koemawm.chord(&mut painel, chord);
        }
        koemawm.run_until(
            &mut painel,
            &log,
            &format!("a file changed by {search:?}"),
            |_| files(&config) != before,
        );
    }
    // Monitores: its page needs koemaWM's answers, which this Painel has no channel to ask
    let before = files(&config);
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "monitores");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    koemawm.type_key(&mut painel, ESC);
    koemawm.wait(&mut painel, Duration::from_millis(300));
    assert_eq!(files(&config), before, "only walked");

    assert_eq!(painel.ended, None, "the same Painel throughout");
    let [appearance, shell, koemawm_toml] = files(&config);
    assert!(appearance.contains("color_scheme = \"light\""), "{appearance}");
    for key in ["theme", "clock", "blur_strength"] {
        assert!(shell.contains(key), "{key} in:\n{shell}");
    }
    for key in [
        "shadow",
        "border_width",
        "repeat_delay",
        "natural_scroll",
        "super_tap",
        "quality",
        "enabled",
    ] {
        assert!(koemawm_toml.contains(key), "{key} in:\n{koemawm_toml}");
    }
    let log = std::fs::read_to_string(&log).unwrap();
    let errors: Vec<_> = log
        .lines()
        .filter(|line| line.contains("panicked") || line.contains("CRITICAL"))
        .collect();
    assert!(errors.is_empty(), "the Painel's log:\n{log}");
}

/// A Painel open on a folder of its own with the keyboard on its window, after `prepare` put
/// what it needs in the runtime folder; its configuration folder and its log.
fn open(name: &str, prepare: impl FnOnce(&Path)) -> (Koemawm, Painel, PathBuf, PathBuf) {
    open_where(name, false, None, prepare)
}

/// [`open`] inside koemaWM, with what the Painel shows read through a bus of the test's.
fn open_seen(name: &str, prepare: impl FnOnce(&Path)) -> (Koemawm, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let (koemawm, painel, config, _) = open_where(name, true, Some(&seen), prepare);
    (koemawm, painel, config, seen)
}

/// [`open`], `inside` koemaWM or as outside it (see [`painel`]).
fn open_where(
    name: &str,
    inside: bool,
    seen: Option<&Seen>,
    prepare: impl FnOnce(&Path),
) -> (Koemawm, Painel, PathBuf, PathBuf) {
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    prepare(&runtime_dir);
    let log = runtime_dir.join("painel.log");
    let mut koemawm = Koemawm::new();
    // as `koemawm` started without `--session`: the window mode, with Alt for the shortcuts
    koemawm.state.window_mode = inside;
    let mut painel = painel(&mut koemawm, &runtime_dir, &config, &log, inside, seen);
    koemawm.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koemawm.wait(&mut painel, Duration::from_secs(2));
    (koemawm, painel, config, log)
}

/// The Painel the tests start has a home of its own, and its caches and state there: nothing of
/// the user's home reaches it or is written to.
#[test]
fn the_painel_started_by_the_tests_has_a_home_of_its_own() {
    let (_koemawm, painel, config, _) = open("painel-home", |_| {});
    let environ = std::fs::read(format!("/proc/{}/environ", painel.child.id())).unwrap();
    let var = |name: &str| {
        let prefix = format!("{name}=");
        (environ.split(|&b| b == 0))
            .find_map(|var| var.strip_prefix(prefix.as_bytes()))
            .map(|value| PathBuf::from(String::from_utf8_lossy(value).into_owned()))
    };
    let home = config.parent().unwrap().parent().unwrap().join("home");
    assert_eq!(var("HOME"), Some(home.clone()));
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    assert_eq!(var("XDG_CACHE_HOME"), Some(cache));
    assert_eq!(var("XDG_STATE_HOME"), Some(home.join(".local/state")));
    // the password is changed by a fake of this runtime folder, never by the machine's `passwd`
    let runtime_dir = config.parent().unwrap().parent().unwrap();
    assert_eq!(var("KOEMA_PASSWD"), Some(runtime_dir.join("passwd")));
    assert_eq!(var("KOEMA_PACMAN_CONF"), Some(runtime_dir.join("pacman.conf")));
    assert_eq!(
        var("KOEMA_AUTOLOGIN_HELPER"),
        Some(runtime_dir.join("autologin-helper"))
    );
    assert_eq!(
        var("KOEMA_GREETD_CONFIG"),
        Some(runtime_dir.join("greetd/koemaos.toml"))
    );
}

impl Koemawm {
    /// Presses `chord` once the control before had a moment, then runs koemaWM until `file`
    /// is no longer `before`, or a while; gives the file then.
    fn change(&mut self, painel: &mut Painel, chord: &[u32], file: &Path, before: &str) -> String {
        self.wait(painel, Duration::from_millis(300));
        self.chord(painel, chord);
        let until = Instant::now() + Duration::from_secs(5);
        while std::fs::read_to_string(file).unwrap_or_default() == before && Instant::now() < until {
            self.wait(painel, Duration::from_millis(50));
        }
        // and the Painel's own reload of the file it watches, after the save settles
        self.wait(painel, Duration::from_millis(500));
        std::fs::read_to_string(file).unwrap_or_default()
    }
}

/// Review, item 8: moving a pinned app keeps the keyboard on the list, so the next key moves it
/// again, after the Painel read the file it wrote.
#[test]
fn the_keyboard_stays_on_the_pinned_apps_after_a_move() {
    let apps = ["koema-test-alfa", "koema-test-beta", "koema-test-gama"];
    let (mut koemawm, mut painel, config, _) = open("painel-fixados", |runtime_dir| {
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        for app in apps {
            let entry = format!("[Desktop Entry]\nType=Application\nName={app}\nExec=true\n");
            std::fs::write(applications.join(format!("{app}.desktop")), entry).unwrap();
        }
        let ids: Vec<String> = apps.iter().map(|app| format!("{app}.desktop")).collect();
        koema_shell::pinned::write(&runtime_dir.join("config/koema"), &ids).unwrap();
    });
    let file = config.join(koema_shell::pinned::FILE);
    let order = |text: &str| -> Vec<usize> {
        let mut found: Vec<_> = (0..apps.len())
            .filter_map(|i| text.find(apps[i]).map(|at| (at, i)))
            .collect();
        found.sort();
        found.into_iter().map(|(_, i)| i).collect()
    };
    let before = std::fs::read_to_string(&file).unwrap();
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "aplicativos fixados");
    koemawm.type_key(&mut painel, ENTER);
    // the first app's Mover para baixo
    let once = koemawm.change(&mut painel, &[SPACE], &file, &before);
    assert_eq!(order(&once), [1, 0, 2], "{once}");
    let twice = koemawm.change(&mut painel, &[SPACE], &file, &once);
    assert_eq!(
        order(&twice),
        [1, 2, 0],
        "the moved app's button still has the keyboard:\n{twice}"
    );
}

/// Review, item 7: a page chosen in the sidebar ends the search typed before, so what is typed
/// next is a search of its own.
#[test]
fn a_page_chosen_in_the_sidebar_ends_the_search() {
    let (mut koemawm, mut painel, config, _) = open("sidebar", |_| {});
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "zzzz");
    // nothing found: the list the arrow moves in is the sidebar's
    for chord in [&[TAB][..], &[DOWN]] {
        koemawm.wait(&mut painel, Duration::from_millis(300));
        koemawm.chord(&mut painel, chord);
    }
    // typed with the sidebar's row focused, through the search's key capture, which adds to
    // the text there
    koemawm.wait(&mut painel, Duration::from_millis(300));
    koemawm.type_text(&mut painel, "sombra das janelas");
    // Enter at once, before the search's own delay: the search took the keyboard with the
    // first key, or Enter would go to the sidebar's row (seen on a loaded machine)
    koemawm.type_key(&mut painel, ENTER);
    let file = config.join("koemawm.toml");
    let shadow = koemawm.change(&mut painel, &[SPACE], &file, "");
    assert!(shadow.contains("shadow = false"), "{shadow}");
}

/// Tab leaves the sidebar in one step, to the chosen page, in a wide and in a narrow window, and
/// Shift+Tab comes back to the chosen row. GTK's list walked Tab row by row and chose each, so the
/// page changed under the keyboard and only the last page's controls were ever reached.
#[test]
fn tab_goes_from_the_sidebar_to_the_chosen_page_without_changing_it() {
    let (mut koemawm, mut painel, _, seen) = open_seen("sidebar-tab", |_| {});
    let chosen = |page: &seen::Screen| {
        (page.nodes().iter())
            .find(|node| node.role == "list item" && node.chosen)
            .map(|node| node.name.clone())
    };
    let focused = |page: &seen::Screen| {
        (page.nodes().iter())
            .find(|node| node.focused)
            .map(|node| (node.role.clone(), node.name.clone()))
    };
    for narrow in [false, true] {
        if narrow {
            koemawm.narrow(&mut painel);
        }
        let page = koemawm.read(&mut painel, &seen);
        let first = chosen(&page).expect("a page chosen");
        koemawm.tab_until(&mut painel, &seen, &[TAB], "list item", &first);
        koemawm.chord(&mut painel, &[TAB]);
        let page = koemawm.until(&mut painel, &seen, "the keyboard out of the sidebar", |page| {
            focused(page).is_some_and(|(role, _)| role != "list item")
        });
        assert_eq!(
            chosen(&page),
            Some(first.clone()),
            "narrow: {narrow}\n{}",
            page.dump()
        );
        koemawm.chord(&mut painel, &[SHIFT, TAB]);
        let page = koemawm.until(&mut painel, &seen, "back in the sidebar", |page| {
            focused(page).is_some_and(|(role, _)| role == "list item")
        });
        assert_eq!(
            focused(&page),
            Some(("list item".to_owned(), first.clone())),
            "narrow: {narrow}\n{}",
            page.dump()
        );
        assert_eq!(chosen(&page), Some(first), "narrow: {narrow}");
    }
}

/// Trocar o layout do teclado nos aplicativos: with the French layout in force
/// the recorder writes the key as that layout has it, and koemaWM then acts by that key.
#[test]
fn a_combination_recorded_in_another_layout_is_written_as_that_layout_types_it_and_acts() {
    let layouts = "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"fr\" }]\n";
    let (mut koemawm, mut painel, config, _) = open_where("recorder-fr", true, None, |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koemawm.toml"), layouts).unwrap();
    });
    let file = config.join("koemawm.toml");
    koemawm.state.load_config(&config);
    // the search typed in the first layout, the one `type_text` knows
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "nova area de trabalho");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.wait(&mut painel, Duration::from_millis(300));
    koemawm.state.switch_layout();
    // the recorder's button, then Alt and the key of the digit 1, which is & in French
    koemawm.type_key(&mut painel, SPACE);
    let written = koemawm.change(&mut painel, &[ALT, KEY_1], &file, layouts);
    // the window mode's own key, Alt, is written as Mod
    assert!(written.contains("new_workspace = \"Mod+ampersand\""), "{written}");

    koemawm.state.load_config(&config);
    let areas = |k: &Koemawm| k.state.workspaces[&k.outputs[0]].list.len();
    let before = areas(&koemawm);
    koemawm.chord(&mut painel, &[ALT, KEY_1]);
    assert_eq!(
        areas(&koemawm),
        before + 1,
        "Alt and that key make an Área de Trabalho"
    );
}

/// The keyboard of `config`'s koemawm.toml: its layouts by name, its options, its repeat rate.
fn keyboard(config: &Path) -> (Vec<String>, Vec<String>, u32) {
    let read = koema_config::load(config, &koema_config::koemawm::Koemawm::default());
    assert_eq!(read.errors, vec![], "the file the Painel wrote");
    let keyboard = read.config.keyboard;
    let layouts = keyboard
        .layouts
        .into_iter()
        .map(|l| format!("{}{}", l.layout, l.variant))
        .collect();
    (layouts, keyboard.options, keyboard.repeat_rate)
}

/// Teclado no Painel, what of it reaches the file: layouts found by the card's
/// search, chosen, moved and taken out, an XKB option chosen, and the repeat rate at its lowest.
#[test]
fn layouts_and_an_option_are_chosen_moved_and_taken_out_from_the_keyboard() {
    let (mut koemawm, mut painel, config, seen) = open_seen("teclado", |_| {});
    let file = config.join("koemawm.toml");
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    // found by `search` in the search of the card `card`, then Tab to the first result, `found`,
    // and Enter, each key once the Painel shows what the one before did
    let add = |koemawm: &mut Koemawm, painel: &mut Painel, card: &str, search: &str, found: &str| {
        koemawm.focus_on(painel, &seen, &format!("Buscar para acrescentar: {card}"));
        koemawm.type_text(painel, search);
        // after the search's own delay
        koemawm.until(painel, &seen, &format!("{found:?} found"), |page| {
            page.says(found)
        });
        koemawm.type_key(painel, TAB);
        // a result's row has no name of its own: its label, right after it, has
        koemawm.until(painel, &seen, &format!("the keyboard on {found:?}"), |page| {
            let nodes = page.nodes();
            (nodes.iter().enumerate()).any(|(i, row)| {
                row.focused && row.role == "list item" && nodes.get(i + 1).is_some_and(|l| l.name == found)
            })
        });
        koemawm.change(painel, &[ENTER], &file, &read());
    };
    let layouts = "Layouts do teclado";
    koemawm.go(&mut painel, &seen, "layouts do teclado");
    add(
        &mut koemawm,
        &mut painel,
        layouts,
        "portuguese brazil",
        "Portuguese (Brazil)",
    );
    assert_eq!(keyboard(&config).0, ["br"]);
    // the keyboard is back on the search
    // a name no other layout or variant has
    add(&mut koemawm, &mut painel, layouts, "dhivehi", "Dhivehi");
    assert_eq!(keyboard(&config).0, ["br", "mv"]);

    // back from the search: the last layout's Tirar da lista, then its Mover para cima
    koemawm.back_to(&mut painel, &seen, "button", "Mover para cima: Dhivehi");
    koemawm.change(&mut painel, &[SPACE], &file, &read());
    assert_eq!(keyboard(&config).0, ["mv", "br"]);
    // the keyboard stayed on the moved layout, now the first: on to its Tirar da lista
    koemawm.focus_on(&mut painel, &seen, "Mover para baixo: Dhivehi");
    koemawm.tab_to(&mut painel, &seen, "button", "Tirar da lista: Dhivehi");
    koemawm.change(&mut painel, &[SPACE], &file, &read());
    assert_eq!(keyboard(&config).0, ["br"]);

    koemawm.go(&mut painel, &seen, "opcoes do teclado");
    let caps = "Caps Lock behavior: Make Caps Lock an additional Esc";
    add(
        &mut koemawm,
        &mut painel,
        "Opções do teclado",
        "make caps lock an additional esc",
        caps,
    );
    assert_eq!(keyboard(&config).1, ["caps:escape"]);

    koemawm.go(&mut painel, &seen, "velocidade da repeticao");
    let before = read();
    koemawm.change(&mut painel, &[HOME], &file, &before);
    assert_eq!(
        keyboard(&config),
        (vec!["br".into()], vec!["caps:escape".into()], 1)
    );
}

/// Teclado no Painel, its last items, as far as the keyboard alone gets: an
/// option dimmed for a reason other than its file still goes back to its default by its card's
/// button, which takes its key out. Outside koemaWM, where only the touchpad's options are
/// dimmed: in the window mode, with the mouse's dimmed too, no key tried here reached the button.
#[test]
fn a_dimmed_option_written_in_the_file_goes_back_to_its_default_by_its_button() {
    let written = "[touchpad]\nspeed = 0.5\n";
    let (mut koemawm, mut painel, config, _) = open("touchpad", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koemawm.toml"), written).unwrap();
    });
    let file = config.join("koemawm.toml");
    koemawm.chord(&mut painel, &[CTRL, F]);
    // the search to the dimmed option itself left the keyboard off its card, so by the card
    // before: the mouse's last option, then on to the next button that takes the keyboard, the
    // touchpad speed's Voltar ao padrão
    koemawm.type_text(&mut painel, "mouse para canhotos");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.wait(&mut painel, Duration::from_millis(300));
    koemawm.type_key(&mut painel, TAB);
    let after = koemawm.change(&mut painel, &[SPACE], &file, written);
    assert!(!after.contains("speed"), "{after}");
}

impl Koemawm {
    /// The option `search` finds first, with the keyboard on its control: each key once the
    /// Painel shows the one before took effect, never after a pause that a loaded machine
    /// outlasts.
    fn go(&mut self, painel: &mut Painel, seen: &Seen, search: &str) {
        self.search(painel, seen, search);
        // where it lands may be no node of the tree's, as a page's own place
        let what = format!("the keyboard off the search for {search:?}");
        self.until(painel, seen, &what, |page| {
            !page
                .find("search box", SEARCH)
                .is_some_and(|search| search.focused)
        });
    }

    /// `search` typed in the Painel's search once it has the keyboard, then Enter: for a page
    /// whose options are all dimmed, where the keyboard stays on the search.
    fn search(&mut self, painel: &mut Painel, seen: &Seen, search: &str) {
        self.chord(painel, &[CTRL, F]);
        self.focus_on(painel, seen, SEARCH);
        self.type_text(painel, search);
        self.type_key(painel, ENTER);
    }

    /// Presses each of `to` in turn, a moment apart, then `last`, and gives `file` as it is once
    /// it changed, or after a while.
    fn press(&mut self, painel: &mut Painel, to: &[&[u32]], last: &[u32], file: &Path) -> String {
        for chord in to {
            self.chord(painel, chord);
            self.wait(painel, Duration::from_millis(300));
        }
        let before = std::fs::read_to_string(file).unwrap_or_default();
        self.change(painel, last, file, &before)
    }
}

/// What the recorder's button of the action `title` says, and whether its Voltar ao padrão is lit;
/// `None` unless its card has its three buttons.
fn shown(page: &seen::Screen, title: &str) -> Option<(String, bool)> {
    let card = page.inside("grid cell", title);
    // Voltar ao padrão, the recorder, Deixar sem atalho
    let [reset, recorder, _] = card.names("button")[..] else {
        return None;
    };
    Some((recorder.to_owned(), card.find("button", reset)?.sensitive))
}

impl Koemawm {
    /// Runs koemaWM until the recorder of the action `title` says `keys` and, when `lit` is
    /// given, its Voltar ao padrão is lit or not as it says.
    fn shows(&mut self, painel: &mut Painel, seen: &Seen, title: &str, keys: &str, lit: Option<bool>) {
        let what = format!("{title}: {keys}, Voltar ao padrão lit {lit:?}");
        self.until(painel, seen, &what, |page| {
            shown(page, title)
                .is_some_and(|(shown, reset)| shown == keys && lit.is_none_or(|lit| lit == reset))
        });
    }
}

const WAITING: &str = "Aperte a combinação… (Esc cancela)";

/// Atalhos e o gravador de atalho, the actions: inside koemaWM in the window
/// mode, an action is given another combination, takes one from another action, is left
/// without one, and goes back to its default alone and with all the others; at each step, what
/// the file has and what the Painel shows.
#[test]
fn an_action_is_recorded_takes_anothers_keys_is_left_without_and_goes_back() {
    let (mut koemawm, mut painel, config, seen) = open_seen("atalhos", |_| {});
    let file = config.join("koemawm.toml");
    let pause = Duration::from_millis(400);

    // the page: the groups, each action with its combination in Alt, and why Alt
    koemawm.go(&mut painel, &seen, "fechar a janela");
    let why = "No modo janela os atalhos usam Alt onde a sessão real usa Super";
    koemawm.until(&mut painel, &seen, "the groups and why Alt", |page| {
        ["Aplicativos", "Janelas", "Áreas de Trabalho", "Teclado e sessão"]
            .iter()
            .all(|group| page.says(group))
            && page.names("label").iter().any(|label| label.starts_with(why))
    });
    koemawm.shows(&mut painel, &seen, "Maximizar a janela", "Alt+Up", Some(false));
    koemawm.shows(&mut painel, &seen, "Fechar a janela", "Alt+F4", Some(false));

    // the recorder waits, then shows what it recorded
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, pause);
    koemawm.shows(&mut painel, &seen, "Fechar a janela", WAITING, None);
    let text = koemawm.press(&mut painel, &[], &[ALT, SHIFT, Q], &file);
    assert_eq!(text, "[shortcuts]\nclose_window = \"Mod+Shift+Q\"\n");
    koemawm.shows(&mut painel, &seen, "Fechar a janela", "Alt+Shift+Q", Some(true));

    // Esc cancels; a letter alone is no combination, and the recorder goes on waiting
    koemawm.go(&mut painel, &seen, "restaurar a janela");
    for (key, then) in [
        (SPACE, WAITING),
        (ESC, "Alt+Down"),
        (SPACE, WAITING),
        (A, WAITING),
        (ESC, "Alt+Down"),
    ] {
        koemawm.type_key(&mut painel, key);
        koemawm.wait(&mut painel, pause);
        koemawm.shows(&mut painel, &seen, "Restaurar a janela", then, None);
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "nothing recorded");

    // a combination of koemaWM's own: the recorder gets it, the Painel's window is not
    // maximized, and the Painel asks before taking it from the other action
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, pause);
    koemawm.chord(&mut painel, &[ALT, UP]);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let window = koemawm.state.focused_window();
    assert!(
        window.is_none_or(|window| !window.is_maximized()),
        "the recorder had Alt+Up"
    );
    let question = "A combinação Alt+Up já é de: Maximizar a janela.";
    koemawm.until(
        &mut painel,
        &seen,
        "the question, Cancelar with the keyboard",
        |page| {
            page.says(question)
                && page
                    .find("button", "Cancelar")
                    .is_some_and(|cancel| cancel.focused)
                && page.find("button", "Trocar").is_some()
        },
    );
    // on to Trocar
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    let taken =
        "[shortcuts]\nclose_window = \"Mod+Shift+Q\"\nmaximize_window = \"\"\nrestore_window = \"Mod+Up\"\n";
    assert_eq!(text, taken);
    koemawm.shows(&mut painel, &seen, "Restaurar a janela", "Alt+Up", Some(true));
    koemawm.shows(&mut painel, &seen, "Maximizar a janela", "Nenhum", Some(true));

    // Voltar ao padrão, before the recorder: Maximizar's default is Restaurar's now, so the
    // Painel asks again; Cancelar, which has the keyboard, changes nothing
    koemawm.go(&mut painel, &seen, "maximizar a janela");
    for chord in [&[SHIFT, TAB][..], &[SPACE]] {
        koemawm.chord(&mut painel, chord);
        koemawm.wait(&mut painel, Duration::from_secs(1));
    }
    let question = "A combinação Alt+Up já é de: Restaurar a janela.";
    koemawm.until(&mut painel, &seen, question, |page| page.says(question));
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    koemawm.until(&mut painel, &seen, "the question gone", |page| {
        !page.says(question)
    });
    koemawm.shows(&mut painel, &seen, "Maximizar a janela", "Nenhum", None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), taken);

    // Deixar sem atalho, beside the recorder
    koemawm.go(&mut painel, &seen, "abrir o terminal");
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, format!("{taken}open_terminal = \"\"\n"));
    koemawm.shows(&mut painel, &seen, "Abrir o terminal", "Nenhum", Some(true));
    // its Voltar ao padrão: the default is nobody's, so no question
    koemawm.go(&mut painel, &seen, "abrir o terminal");
    let text = koemawm.press(&mut painel, &[&[SHIFT, TAB]], &[SPACE], &file);
    assert_eq!(text, taken);
    koemawm.shows(&mut painel, &seen, "Abrir o terminal", "Alt+Return", Some(false));

    koemawm.go(&mut painel, &seen, "todos os atalhos");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\n", "every action back to its default");
    for (action, keys) in [
        ("Fechar a janela", "Alt+F4"),
        ("Maximizar a janela", "Alt+Up"),
        ("Restaurar a janela", "Alt+Down"),
    ] {
        koemawm.shows(&mut painel, &seen, action, keys, Some(false));
    }

    // the terminal of the shortcuts: the system's own until one is chosen (the browser is the
    // Aplicativos padrão page's)
    let lists = [("Terminal dos atalhos", "Padrão: $TERMINAL, foot ou outro")];
    // dimmed in the window mode, with why and the way to the shortcut that opens the Menu
    let why = "Vale só na sessão real";
    let page = koemawm.until(
        &mut painel,
        &seen,
        "the lists' defaults, Toque de Super dimmed",
        |page| {
            let tap = page.inside("grid cell", "Toque de Super");
            (lists.iter())
                .all(|(list, default)| page.inside("grid cell", list).names("combo box") == [*default])
                && tap
                    .find("switch", "Toque de Super")
                    .is_some_and(|tap| !tap.sensitive)
                && tap.names("label").iter().any(|label| label.starts_with(why))
        },
    );
    let tap = page.inside("grid cell", "Toque de Super");
    seen.click(tap.find("button", "Ir até lá").expect("Ir até lá"));
    koemawm.wait(&mut painel, pause);
    koemawm.until(&mut painel, &seen, "the keyboard on Alt+S", |page| {
        let menu = page.inside("grid cell", "Abrir o Menu Iniciar");
        menu.find("button", "Alt+S").is_some_and(|keys| keys.focused)
    });

    // a letter typed in the search shows the results in the page's place; taken out, the page
    // (a title of the page's groups tells them apart: the results name its options too)
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "a");
    koemawm.wait(&mut painel, Duration::from_secs(1));
    koemawm.until(&mut painel, &seen, "the results", |page| {
        page.says("Resultados da busca") && !page.says("Teclado e sessão")
    });
    koemawm.type_key(&mut painel, BACKSPACE);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    koemawm.until(&mut painel, &seen, "the page back", |page| {
        !page.says("Resultados da busca") && page.says("Teclado e sessão")
    });
    assert_eq!(painel.ended, None);
}

/// Atalhos e o gravador de atalho, the user's own shortcuts: one is made in
/// its window, with its combination recorded and its command typed, then edited, then deleted;
/// and all of them go at once by the card's Voltar ao padrão, which asks first.
#[test]
fn a_shortcut_of_the_users_is_made_edited_and_deleted_and_all_go_at_once() {
    let (mut koemawm, mut painel, config, seen) = open_seen("seus-atalhos", |_| {});
    // runs koemaWM until labels of the Painel's say each of `yes` and none of `no`, as the rows of
    // the card do
    let says = |koemawm: &mut Koemawm, painel: &mut Painel, yes: &[&str], no: &[&str]| {
        let what = format!("{yes:?} and none of {no:?}");
        koemawm.until(painel, &seen, &what, |page| {
            yes.iter().all(|text| page.says(text)) && !no.iter().any(|text| page.says(text))
        })
    };
    let file = config.join("koemawm.toml");
    // in the shortcut's window: the recorder, which says `shown` once it has `keys`, the command,
    // Cancelar, Gravar; each key once the Painel shows what the one before did
    let fill =
        |koemawm: &mut Koemawm, painel: &mut Painel, keys: Option<&[u32]>, shown: &str, command: &str| {
            if let Some(keys) = keys {
                koemawm.focus_on(painel, &seen, "Gravar a combinação");
                koemawm.type_key(painel, SPACE);
                koemawm.focus_on(painel, &seen, "Aperte a combinação… (Esc cancela)");
                koemawm.chord(painel, keys);
            }
            koemawm.focus_on(painel, &seen, shown);
            koemawm.type_key(painel, TAB);
            koemawm.focus_on(painel, &seen, "Comando");
            koemawm.type_text(painel, command);
            koemawm.type_key(painel, TAB);
            koemawm.focus_on(painel, &seen, "Cancelar");
            koemawm.type_key(painel, TAB);
            koemawm.focus_on(painel, &seen, "Gravar");
            let before = std::fs::read_to_string(&file).unwrap_or_default();
            koemawm.change(painel, &[SPACE], &file, &before)
        };

    // with none yet, the card's first button is Novo atalho
    koemawm.go(&mut painel, &seen, "seus atalhos");
    koemawm.type_key(&mut painel, SPACE);
    let text = fill(
        &mut koemawm,
        &mut painel,
        Some(&[CTRL, ALT, T]),
        "Alt+Ctrl+T",
        "konsole",
    );
    let made = |keys: &str, command: &str| {
        format!("\n[[shortcuts.custom]]\nkeys = \"{keys}\"\ncommand = [{command}]\n")
    };
    assert_eq!(
        text,
        format!("[shortcuts]\n{}", made("Mod+Ctrl+T", "\"konsole\""))
    );
    // and the shortcut's window closed
    let row = says(
        &mut koemawm,
        &mut painel,
        &["Alt+Ctrl+T", "konsole"],
        &["Combinação"],
    );
    assert!(row.find("button", "Editar: konsole").is_some(), "{}", row.dump());

    // now the card's first button is the shortcut's Editar; the command typed takes the place
    // of the one there, selected
    koemawm.go(&mut painel, &seen, "seus atalhos");
    koemawm.type_key(&mut painel, SPACE);
    let text = fill(&mut koemawm, &mut painel, None, "Alt+Ctrl+T", "konsole relogio");
    assert_eq!(
        text,
        format!("[shortcuts]\n{}", made("Mod+Ctrl+T", "\"konsole\", \"relogio\""))
    );
    says(&mut koemawm, &mut painel, &["konsole relogio"], &["konsole"]);

    // Apagar, after Editar
    koemawm.go(&mut painel, &seen, "seus atalhos");
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\n", "deleted");
    says(&mut koemawm, &mut painel, &[], &["Alt+Ctrl+T", "konsole relogio"]);

    // Abrir o terminal without its combination, which a shortcut of the user's then takes
    koemawm.go(&mut painel, &seen, "abrir o terminal");
    koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    koemawm.go(&mut painel, &seen, "seus atalhos");
    koemawm.type_key(&mut painel, SPACE);
    let text = fill(
        &mut koemawm,
        &mut painel,
        Some(&[ALT, ENTER]),
        "Alt+Return",
        "konsole",
    );
    let both = format!(
        "[shortcuts]\nopen_terminal = \"\"\n{}",
        made("Mod+Return", "\"konsole\"")
    );
    assert_eq!(text, both);
    says(&mut koemawm, &mut painel, &["Alt+Return", "konsole"], &[]);

    // every action back is refused while that shortcut has a default: a message, closed by
    // its one button
    koemawm.go(&mut painel, &seen, "todos os atalhos");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let why =
        "Alt+Return, de Abrir o terminal, é do atalho que roda konsole: mude ou apague antes aquele atalho.";
    let refused = "Os atalhos não voltaram ao padrão.";
    says(&mut koemawm, &mut painel, &[refused, why], &[]);
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    says(&mut koemawm, &mut painel, &[], &[refused]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), both, "refused");

    // the card's Voltar ao padrão, before the shortcut's Editar, asks; Cancelar has the keyboard
    koemawm.go(&mut painel, &seen, "seus atalhos");
    for chord in [&[SHIFT, TAB][..], &[SPACE]] {
        koemawm.chord(&mut painel, chord);
        koemawm.wait(&mut painel, Duration::from_secs(1));
    }
    let question = "Apagar todos os seus atalhos?";
    koemawm.until(
        &mut painel,
        &seen,
        "the question, Cancelar with the keyboard",
        |page| {
            page.says(question)
                && page
                    .find("button", "Cancelar")
                    .is_some_and(|cancel| cancel.focused)
                && page.find("button", "Apagar todos").is_some()
        },
    );
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    says(&mut koemawm, &mut painel, &["Alt+Return"], &[question]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), both, "cancelled");
    koemawm.go(&mut painel, &seen, "seus atalhos");
    koemawm.chord(&mut painel, &[SHIFT, TAB]);
    koemawm.wait(&mut painel, Duration::from_millis(300));
    koemawm.type_key(&mut painel, SPACE);
    // Apagar todos, after Cancelar, once the question has the keyboard
    koemawm.focus_on(&mut painel, &seen, "Cancelar");
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\nopen_terminal = \"\"\n", "all deleted");
    says(&mut koemawm, &mut painel, &[], &["Alt+Return"]);

    koemawm.go(&mut painel, &seen, "todos os atalhos");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\n", "and now every action goes back");
    assert_eq!(painel.ended, None);
}

/// Saved as an editor does, and as a command run by the user does: a new file renamed over the old.
fn save(file: &Path, text: &str) {
    let new = file.with_extension("novo");
    std::fs::write(&new, text).unwrap();
    std::fs::rename(new, file).unwrap();
}

/// `dump` without the lines of a clock to the second (`dd/mm/aaaa HH:MM:SS`, as the Data e hora page
/// shows, moving each second): two readings a second or more apart are never the same with it.
fn without_the_clock(dump: &str) -> String {
    let is_clock = |line: &str| {
        let Some(text) = line.strip_suffix('"') else {
            return false;
        };
        let tail = text.get(text.len().saturating_sub(19)..).unwrap_or("");
        tail.len() == 19
            && tail
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect::<String>()
                == "00/00/0000 00:00:00"
    };
    dump.lines()
        .filter(|line| !is_clock(line))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Koemawm {
    /// Runs koemaWM until the Painel shows what `done` wants, and gives what it shows then.
    fn until(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        what: &str,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        self.until_within(painel, seen, TIMEOUT, what, done)
    }

    /// What the Painel shows, read while koemaWM runs: a Painel that asks koemaWM meanwhile
    /// answers the reading only once answered.
    fn read(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        thread::scope(|scope| {
            let reading = scope.spawn(|| seen.screen());
            while !reading.is_finished() {
                self.turn(painel);
                thread::sleep(Duration::from_millis(5));
            }
            reading.join().unwrap()
        })
    }

    /// Runs koemaWM until the keyboard is on what is named `name` in the Painel.
    fn focus_on(&mut self, painel: &mut Painel, seen: &Seen, name: &str) -> seen::Screen {
        self.until(painel, seen, &format!("the keyboard on {name:?}"), |page| {
            page.nodes().iter().any(|node| node.focused && node.name == name)
        })
    }

    /// [`until`](Self::until) on one reading, for what keeps changing by itself, as a countdown
    /// each second: two readings in a row, each up to a second or more on a loaded machine, would
    /// never be the same. Only for what no torn reading can show.
    fn until_once(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        what: &str,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.wait(painel, Duration::from_millis(200));
            let screen = self.read(painel, seen);
            if done(&screen) {
                return screen;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: never shown, in\n{}",
                screen.dump()
            );
        }
    }

    /// [`until`](Self::until), for up to `long`.
    fn until_within(
        &mut self,
        painel: &mut Painel,
        seen: &Seen,
        long: Duration,
        what: &str,
        done: impl Fn(&seen::Screen) -> bool,
    ) -> seen::Screen {
        let deadline = Instant::now() + long;
        for tries in 1.. {
            self.wait(painel, Duration::from_millis(200));
            let screen = self.read(painel, seen);
            // a reading takes a round trip per node, 100 ms to 5 s in all (the Atalhos page, some
            // 440 nodes, on a loaded machine), and a change made meanwhile (as a click's, 250 ms
            // after it) tears it: old above, new below. So what is shown is taken only when a
            // second reading right after is the same; and a few tries are had whatever `long`
            // is, since one torn pair of long readings can use all of it.
            if done(&screen) {
                let again = self.read(painel, seen);
                if without_the_clock(&again.dump()) == without_the_clock(&screen.dump()) && done(&again) {
                    return again;
                }
            }
            assert!(
                Instant::now() < deadline || tries < 3,
                "{what}: never shown, the same on two readings in a row, in\n{}",
                screen.dump()
            );
        }
        unreachable!()
    }
}

/// Teclado no Painel, what the pages show: inside koemaWM in the window mode,
/// the Teclado page follows the file as it is saved under it (layouts, a layout XKB lacks, a
/// value and a list that are not valid), and the Mouse e touchpad page is dimmed whole, with an
/// option written in the file still going back to its default by its button.
#[test]
fn the_teclado_and_mouse_pages_show_the_file_as_it_is_saved_under_them() {
    let (mut koemawm, mut painel, config, seen) = open_seen("teclado-visto", |_| {});
    let file = config.join("koemawm.toml");

    koemawm.go(&mut painel, &seen, "layouts do teclado");
    // with the name of the layout koemaWM has in force
    let none = "Nenhum escolhido: vale o do sistema, agora ";
    let search = "Buscar para acrescentar: Layouts do teclado";
    koemawm.until(&mut painel, &seen, "the layout in force, the search on", |page| {
        page.says("Dispositivos do compositor")
            && (page.names("label").iter())
                .any(|label| label.starts_with(none) && label.len() > none.len() + 1)
            && page
                .find("search box", search)
                .is_some_and(|search| search.sensitive)
    });

    // four layouts fill the list: the search is off
    let layouts = |variant: &str| {
        format!(
            "[keyboard]\nlayouts = [{{ layout = \"us\"{variant} }}, {{ layout = \"br\" }}, \
             {{ layout = \"fr\" }}, {{ layout = \"mv\" }}]\n"
        )
    };
    save(&file, &layouts(""));
    let page = koemawm.until(&mut painel, &seen, "the four layouts", |page| {
        page.says("Dhivehi")
    });
    for name in ["English (US)", "Portuguese (Brazil)", "French"] {
        assert!(page.says(name), "{name} in\n{}", page.dump());
    }
    assert!(!page.find("search box", search).unwrap().sensitive, "full");
    // one taken out: the search is back
    seen.click(page.find("button", "Tirar da lista: Dhivehi").unwrap());
    let page = koemawm.until(&mut painel, &seen, "three layouts", |page| !page.says("Dhivehi"));
    assert!(page.find("search box", search).unwrap().sensitive);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("mv"));

    // a layout XKB lacks is marked, with what koemaWM does with the list
    save(&file, &layouts(", variant = \"nao-existe\""));
    let unknown = "O XKB deste sistema não tem este layout: o koemaWM recusa a lista e fica com a anterior.";
    koemawm.until(&mut painel, &seen, "the layout marked", |page| page.says(unknown));

    // a value out of range says why on its card, which stays changeable
    save(&file, "[keyboard]\nrepeat_delay = 5\n");
    let invalid = "O valor no arquivo não vale:";
    let page = koemawm.until(&mut painel, &seen, "the value that is not valid", |page| {
        page.names("label").iter().any(|label| label.starts_with(invalid))
    });
    let delay = page.inside("grid cell", "Atraso da repetição");
    assert!(
        delay.find("slider", "Atraso da repetição").unwrap().sensitive,
        "{}",
        delay.dump()
    );
    assert_eq!(
        delay.names("label").last(),
        Some(&"O valor no arquivo não vale: precisa ser um número inteiro de 100 a 2000")
    );

    // a list that is not valid dims its card, which says why and leads to the file
    save(
        &file,
        "[keyboard]\nrepeat_delay = 5\noptions = [\"caps:escape\", 3]\n",
    );
    // (the tree does not say a list's card is dimmed: its button to the file tells)
    let leads = |page: &seen::Screen| page.find("button", "Abrir o arquivo").is_some();
    let page = koemawm.until(&mut painel, &seen, "the list in error", leads);
    let why = "A lista no arquivo tem um erro e não é mudada aqui até ser corrigida:";
    let labels = page.names("label");
    assert!(
        labels.iter().any(|label| label.starts_with(why)),
        "{}",
        page.dump()
    );

    // the file gone: both cards as before
    std::fs::remove_file(&file).unwrap();
    let page = koemawm.until(&mut painel, &seen, "the cards back", |page| !leads(page));
    assert!(!page.names("label").iter().any(|label| label.starts_with(invalid)));

    // the repeat delay at its end: its Voltar ao padrão lights
    koemawm.go(&mut painel, &seen, "atraso da repeticao");
    let reset = "Voltar ao padrão: Atraso da repetição";
    koemawm.until(&mut painel, &seen, "its Voltar ao padrão off", |page| {
        page.find("button", reset).is_some_and(|reset| !reset.sensitive)
    });
    koemawm.press(&mut painel, &[], &[END], &file);
    koemawm.until(&mut painel, &seen, "its Voltar ao padrão lit", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });

    // Mouse e touchpad, by the page's name: in the window mode every option is dimmed
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "mouse e touchpad");
    koemawm.type_key(&mut painel, ENTER);
    let speed = "Velocidade do touchpad";
    let page = koemawm.until(&mut painel, &seen, "the page", |page| page.says(speed));
    let controls: Vec<_> = ["switch", "slider"]
        .into_iter()
        .flat_map(|role| page.all(role))
        .collect();
    assert!(
        controls.len() >= 8 && controls.iter().all(|control| !control.sensitive),
        "{}",
        page.dump()
    );
    // each card says why
    let why =
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.";
    let whys = page
        .names("label")
        .into_iter()
        .filter(|label| *label == why)
        .count();
    assert_eq!(whys, controls.len(), "{}", page.dump());

    // written in the file, it can still go back to its default, and stays dimmed
    save(&file, "[touchpad]\nspeed = 0.5\n");
    let reset = "Voltar ao padrão: Velocidade do touchpad";
    let lit = |page: &seen::Screen| page.find("button", reset).is_some_and(|reset| reset.sensitive);
    let page = koemawm.until(&mut painel, &seen, "its Voltar ao padrão lit", lit);
    seen.click(page.find("button", reset).unwrap());
    let page = koemawm.until(&mut painel, &seen, "its Voltar ao padrão off", |page| !lit(page));
    assert!(!std::fs::read_to_string(&file).unwrap().contains("speed"));
    assert!(!page.find("slider", speed).unwrap().sensitive);
    assert_eq!(painel.ended, None);
}

/// Temas e Barra de Tarefas no Painel, what the pages show and write: inside
/// koemaWM in the window mode, the Temas page lists the built-in Temas and the user's as they are
/// saved, each with its sample or its error, and writes the one chosen, by a click and by the
/// keyboard; the Barra de Tarefas page moves, takes out and brings back the pinned apps and
/// changes the clock, its drawn bar following. (That the bar on the screen follows these files is
/// Koema Shell's, in its own tests.)
#[test]
fn the_temas_and_barra_de_tarefas_pages_show_and_write_what_is_chosen() {
    let apps = ["koema-test-alfa", "koema-test-beta", "koema-test-gama"];
    let (mut koemawm, mut painel, config, seen) = open_seen("temas", |runtime_dir| {
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        for app in apps {
            let entry = format!("[Desktop Entry]\nType=Application\nName={app}\nExec=true\n");
            std::fs::write(applications.join(format!("{app}.desktop")), entry).unwrap();
        }
        let ids: Vec<String> = apps.iter().map(|app| format!("{app}.desktop")).collect();
        koema_shell::pinned::write(&runtime_dir.join("config/koema"), &ids).unwrap();
        std::fs::create_dir_all(runtime_dir.join("config/koema/themes")).unwrap();
    });
    let shell = config.join("shell.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    let tema = "toggle button";
    // a Tema's row has a sample of the bar when it has the sample's clock and its two Áreas de
    // Trabalho, which are toggle buttons too
    let sample = |page: &seen::Screen, name: &str| page.inside(tema, name).names("label").len() == 4;
    let area = |name: &str| name.starts_with("Área de Trabalho ");
    let temas = |page: &seen::Screen| -> Vec<String> {
        let names = page.names(tema).into_iter();
        names.filter(|name| !area(name)).map(str::to_owned).collect()
    };
    let chosen = |page: &seen::Screen| -> Vec<String> {
        (page.all(tema).into_iter())
            .filter(|tema| tema.chosen && !area(&tema.name))
            .map(|tema| tema.name.clone())
            .collect()
    };

    koemawm.go(&mut painel, &seen, "temas");
    let builtins = ["Automático", "Koema Escuro", "Koema Claro"];
    koemawm.until(
        &mut painel,
        &seen,
        "the built-in Temas, Automático chosen",
        |page| {
            temas(page) == builtins
                && builtins.iter().all(|name| sample(page, name))
                && chosen(page) == ["Automático"]
        },
    );

    // from the keyboard: the next Tema, chosen with the keyboard still on it
    koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &shell);
    let page = koemawm.until(
        &mut painel,
        &seen,
        "Koema Escuro chosen, with the keyboard",
        |page| chosen(page) == ["Koema Escuro"] && page.find(tema, "Koema Escuro").is_some_and(|b| b.focused),
    );
    assert_eq!(read(&shell), "theme = \"Koema Escuro\"\n");
    seen.click(page.find(tema, "Automático").unwrap());
    koemawm.until(&mut painel, &seen, "Automático again", |page| {
        chosen(page) == ["Automático"]
    });

    // two Temas of the user's saved under it, one with an error: its line and its reason
    let builtin = include_str!("../../koema-shell/themes/koema-escuro.css");
    let green = "\n.taskbar { background: rgba(20, 110, 50, 0.85); }\n";
    let broken = "\n.taskbar-clock { color: naoecor; }\n";
    std::fs::write(config.join("themes/meu.css"), format!("{builtin}{green}")).unwrap();
    std::fs::write(config.join("themes/quebrado.css"), format!("{builtin}{broken}")).unwrap();
    let page = koemawm.until(&mut painel, &seen, "the user's Temas", |page| {
        page.find(tema, "quebrado.css").is_some()
    });
    assert_eq!(temas(&page)[3..], ["meu.css", "quebrado.css"]);
    assert!(sample(&page, "meu.css"), "{}", page.dump());
    let mine = page.inside(tema, "meu.css");
    assert!(
        !mine
            .names("label")
            .iter()
            .any(|label| label.starts_with("Este Tema"))
    );
    let error = page.inside(tema, "quebrado.css");
    let line = builtin.lines().count() + 2;
    assert_eq!(
        error.names("label")[1..],
        [format!(
            "Este Tema tem um erro e a barra não o usa:\nlinha {line}: \"naoecor\" is not a valid color name."
        )],
        "its error, and no sample:\n{}",
        error.dump()
    );

    // a click chooses and writes it
    let reset = "Voltar ao padrão: Tema";
    seen.click(page.find(tema, "Koema Claro").unwrap());
    // the choice and the button change together, 250 ms after the click, as GTK clicks
    koemawm.until(&mut painel, &seen, "Koema Claro chosen", |page| {
        chosen(page) == ["Koema Claro"] && page.find("button", reset).is_some_and(|b| b.sensitive)
    });
    assert_eq!(read(&shell), "theme = \"Koema Claro\"\n");
    // the one with the error is written too, and the page says the bar stays as it was
    let stays = "O Tema escolhido tem um erro: a barra continua com o que estava em vigor.";
    seen.click(page.find(tema, "quebrado.css").unwrap());
    koemawm.until(&mut painel, &seen, "the chosen Tema's error", |page| {
        chosen(page) == ["quebrado.css"] && page.names("label").iter().any(|label| label.starts_with(stays))
    });
    assert_eq!(read(&shell), "theme = \"quebrado.css\"\n");
    seen.click(page.find(tema, "Automático").unwrap());
    // as above, the note too
    koemawm.until(&mut painel, &seen, "Automático chosen", |page| {
        chosen(page) == ["Automático"]
            && !page.names("label").iter().any(|label| label.starts_with(stays))
            && page.find("button", reset).is_some_and(|b| !b.sensitive)
    });
    assert!(!read(&shell).contains("theme"), "{}", read(&shell));

    // Barra de Tarefas: the drawn bar and the list have the pinned apps, in the file's order
    let pinned = config.join(koema_shell::pinned::FILE);
    koemawm.go(&mut painel, &seen, "aplicativos fixados");
    let order = |page: &seen::Screen| -> (Vec<String>, Vec<String>) {
        let own = |names: Vec<&str>| -> Vec<String> {
            (names.into_iter())
                .filter(|name| name.starts_with("koema-test-"))
                .map(str::to_owned)
                .collect()
        };
        (own(page.names("button")), own(page.names("label")))
    };
    let both = |apps: &[&str]| {
        let apps: Vec<String> = apps.iter().map(|app| app.to_string()).collect();
        (apps.clone(), apps)
    };
    let [alfa, beta, gama] = apps;
    let page = koemawm.until(&mut painel, &seen, "the pinned apps", |page| {
        order(page) == both(&apps)
    });
    let click = |page: &seen::Screen, name: &str| seen.click(page.find("button", name).unwrap());
    click(&page, "Mover para baixo: koema-test-alfa");
    let page = koemawm.until(&mut painel, &seen, "alfa after beta", |page| {
        order(page) == both(&[beta, alfa, gama])
    });
    let text = read(&pinned);
    assert!(text.find(beta) < text.find(alfa), "{text}");
    click(&page, "Tirar da barra: koema-test-beta");
    let page = koemawm.until(&mut painel, &seen, "beta out", |page| {
        order(page) == both(&[alfa, gama])
    });
    assert!(!read(&pinned).contains(beta));
    // back to the default apps: none of the test's is one
    click(&page, "Voltar ao padrão: Aplicativos fixados");
    let page = koemawm.until(&mut painel, &seen, "the default apps", |page| {
        order(page) == both(&[])
    });
    assert!(
        !page
            .find("button", "Voltar ao padrão: Aplicativos fixados")
            .unwrap()
            .sensitive
    );
    // which default apps show depends on what the machine has installed
    assert_eq!(read(&pinned).trim(), "", "the key is gone");

    // the clock: 12 hours without the date, and back, on the drawn bar too
    let clock = |page: &seen::Screen| -> String {
        let labels = page.names("label");
        let at = labels
            .iter()
            .position(|label| *label == "Aplicativos fixados")
            .unwrap();
        labels[at - 1].to_owned()
    };
    assert!(clock(&page).contains('\n'), "with the date: {:?}", clock(&page));
    koemawm.go(&mut painel, &seen, "relogio");
    let text = koemawm.press(
        &mut painel,
        &[&[SPACE], &[DOWN], &[DOWN], &[DOWN]],
        &[ENTER],
        &shell,
    );
    assert!(text.contains("clock = \"12h\""), "{text}");
    let page = koemawm.until(&mut painel, &seen, "the clock in 12 hours", |page| {
        clock(page).ends_with('M')
    });
    assert!(
        !clock(&page).contains('\n'),
        "without the date: {:?}",
        clock(&page)
    );
    let text = koemawm.press(&mut painel, &[&[SPACE], &[UP], &[UP], &[UP]], &[ENTER], &shell);
    assert!(!text.contains("12h"), "{text}");
    koemawm.until(&mut painel, &seen, "the clock with the date", |page| {
        clock(page).contains('\n') && !clock(page).contains('M')
    });
    // Faixa de erros: a pinned file with an error dims the apps' card, which
    // says the file, the line and why and leads to the file, until it is fixed
    // with no default app installed, as in the test container, nothing on the card takes the
    // keyboard: it stays on the search
    koemawm.search(&mut painel, &seen, "aplicativos fixados");
    save(&pinned, "apps = [\"a\" \"b\"]\n");
    let leads = |page: &seen::Screen| page.find("button", "Abrir o arquivo").is_some();
    let page = koemawm.until(&mut painel, &seen, "the pinned apps in error", leads);
    let labels = page.names("label");
    assert!(
        labels.iter().any(|label| label.contains("pinned.toml:1: ")),
        "{}",
        page.dump()
    );
    std::fs::remove_file(&pinned).unwrap();
    koemawm.until(&mut painel, &seen, "the pinned apps back", |page| !leads(page));
    assert_eq!(painel.ended, None);
}

/// A page found by its name gets the keyboard on its first control each time, also when it was
/// there before: the page remembers where the keyboard was, and going forward from there led
/// nowhere, leaving it on the search.
#[test]
fn a_page_searched_by_its_name_again_gets_the_keyboard_again() {
    let (mut koemawm, mut painel, _, seen) = open_seen("de-novo", |_| {});
    for search in ["temas", "aparencia", "temas"] {
        koemawm.go(&mut painel, &seen, search);
        koemawm.until(&mut painel, &seen, search, |page| {
            page.all("toggle button").iter().any(|control| control.focused)
        });
    }
    koemawm.go(&mut painel, &seen, "temas");
    koemawm.until(&mut painel, &seen, "Temas once more", |page| {
        page.find("toggle button", "Automático")
            .is_some_and(|tema| tema.focused)
    });
    assert_eq!(painel.ended, None);
}

/// Janelas e Efeitos de Fundo, what the Painel writes from the keyboard: quick
/// separate taps on a slider each count and none is taken back, a switch turns with Espaço and
/// with Enter without the search taking them, and the Desfoque's strength stops at its four
/// points and goes back to its default. (That koemaWM and the bar follow these files is in
/// their own tests.)
#[test]
fn the_janelas_and_efeitos_pages_write_each_key_and_none_goes_back() {
    let (mut koemawm, mut painel, config, seen) = open_seen("janelas", |_| {});
    let file = config.join("koemawm.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    let number = |text: &str, key: &str| -> Option<f64> {
        let line = text.lines().find(|line| line.starts_with(key))?;
        line.split('=').nth(1)?.trim().parse().ok()
    };

    koemawm.go(&mut painel, &seen, "cantos das janelas");
    let cards = [
        "Cantos das janelas",
        "Sombra das janelas",
        "Áreas de Trabalho ao começar",
    ];
    koemawm.until(&mut painel, &seen, "the sidebar's title and the cards", |page| {
        page.says("Janelas") && cards.iter().all(|card| page.says(card))
    });
    // six taps a second from the default, 8: each one counts, also those before the save
    let mut radii = vec![];
    for _ in 0..5 {
        koemawm.chord(&mut painel, &[RIGHT]);
        koemawm.wait(&mut painel, Duration::from_millis(160));
        radii.extend(number(&read(&file), "corner_radius"));
    }
    koemawm.wait(&mut painel, Duration::from_secs(2));
    radii.extend(number(&read(&file), "corner_radius"));
    assert_eq!(radii.last(), Some(&13.0), "{radii:?}");
    assert!(radii.is_sorted(), "never back: {radii:?}");
    let text = koemawm.press(&mut painel, &[], &[HOME], &file);
    assert_eq!(number(&text, "corner_radius"), Some(0.0), "{text}");
    let text = koemawm.press(&mut painel, &[], &[END], &file);
    assert_eq!(number(&text, "corner_radius"), Some(16.0), "{text}");

    // the switch: Espaço and Enter each turn it, and the page stays, with no search begun
    koemawm.go(&mut painel, &seen, "sombra das janelas");
    // whether the switch is on, with the keyboard on it: the page, not a search
    let shadow = |koemawm: &mut Koemawm, painel: &mut Painel, on: bool| {
        let what = format!("the shadow's switch on {on}, with the keyboard");
        koemawm.until(painel, &seen, &what, |page| {
            (page.find("switch", "Sombra das janelas"))
                .is_some_and(|switch| switch.chosen == on && switch.focused)
        });
    };
    shadow(&mut koemawm, &mut painel, true);
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert!(text.contains("shadow = false"), "{text}");
    shadow(&mut koemawm, &mut painel, false);
    let text = koemawm.press(&mut painel, &[], &[ENTER], &file);
    assert!(!text.contains("shadow = false"), "{text}");
    shadow(&mut koemawm, &mut painel, true);

    // Áreas de Trabalho ao começar in 3: its Voltar ao padrão lights
    koemawm.go(&mut painel, &seen, "areas de trabalho ao comecar");
    let reset = "Voltar ao padrão: Áreas de Trabalho ao começar";
    let lit = |koemawm: &mut Koemawm, painel: &mut Painel, lit: bool| {
        let what = format!("its Voltar ao padrão lit {lit}");
        koemawm.until(painel, &seen, &what, |page| {
            page.find("button", reset)
                .is_some_and(|reset| reset.sensitive == lit)
        });
    };
    lit(&mut koemawm, &mut painel, false);
    let text = koemawm.press(&mut painel, &[&[RIGHT]], &[RIGHT], &file);
    assert_eq!(number(&text, "initial"), Some(3.0), "{text}");
    lit(&mut koemawm, &mut painel, true);

    // Efeitos de Fundo: the strength has four points, from 0 to its default, 1
    let shell = config.join("shell.toml");
    koemawm.go(&mut painel, &seen, "forca do desfoque");
    let mut stops = vec![];
    let text = koemawm.press(&mut painel, &[], &[HOME], &shell);
    stops.extend(number(&text, "blur_strength"));
    for _ in 0..2 {
        let text = koemawm.press(&mut painel, &[], &[RIGHT], &shell);
        stops.extend(number(&text, "blur_strength"));
    }
    assert_eq!(stops, [0.0, 0.33, 0.67]);
    let text = koemawm.press(&mut painel, &[], &[RIGHT], &shell);
    assert!(
        number(&text, "blur_strength").is_none_or(|strength| strength == 1.0),
        "{text}"
    );
    // a point more there is not
    koemawm.chord(&mut painel, &[RIGHT]);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(read(&shell), text);
    koemawm.press(&mut painel, &[], &[HOME], &shell);
    let reset = "Voltar ao padrão: Força do Desfoque";
    let lit = |page: &seen::Screen| page.find("button", reset).is_some_and(|reset| reset.sensitive);
    let page = koemawm.until(&mut painel, &seen, "its Voltar ao padrão lit", lit);
    seen.click(page.find("button", reset).unwrap());
    koemawm.until(&mut painel, &seen, "its Voltar ao padrão off", |page| !lit(page));
    assert!(!read(&shell).contains("blur_strength"), "{}", read(&shell));
    assert_eq!(painel.ended, None);
}

/// The Tiling page in a narrow window, from the keyboard. A `default_layout`
/// that is no layout is shown as the file has it, with koemaWM's reason, and the file is not
/// touched by opening the page nor by the folder `layouts/` being made, filled and emptied
/// under it; a choice then writes its key alone, and koemaWM reads each as it is written.
#[test]
fn the_tiling_page_keeps_a_name_it_does_not_know_follows_the_folder_and_writes_each_key() {
    let start = "# o meu arquivo\n[tiling]\ndefault_layout = \"sumiu\" # some dia\n";
    let (mut koemawm, mut painel, config, seen) = open_seen("tiling", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koemawm.toml"), start).unwrap();
    });
    let file = config.join("koemawm.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    koemawm.narrow(&mut painel);

    koemawm.go(&mut painel, &seen, "layout padrao");
    let why = "O valor no arquivo não vale: não há layout com este nome na pasta layouts/";
    let shows = |page: &seen::Screen, name: &str| page.inside("grid cell", "Layout padrão").says(name);
    koemawm.until(&mut painel, &seen, "the page, the name and the reason", |page| {
        page.says("Tiling") && shows(page, "sumiu") && page.says(why)
    });
    assert_eq!(read(&file), start, "opening the page writes nothing");
    // koemaWM's reason, the one of the Faixa de erros, is the card's
    koemawm.state.load_config(&config);
    let errors: Vec<_> = (koemawm.state.config_errors.iter())
        .map(|e| e.reason.clone())
        .collect();
    assert_eq!(
        errors,
        ["default_layout: não há layout com este nome na pasta layouts/"]
    );
    // the windows drawn on top, one for each border
    let page = koemawm.read(&mut painel, &seen);
    for window in ["Em foco", "Sem foco", "Monóculo", "Flutuante"] {
        assert!(page.says(window), "{window} in:\n{}", page.dump());
    }

    // the folder made under the open Painel, then a layout with the name: the reason goes
    let layouts = config.join("layouts");
    std::fs::create_dir_all(&layouts).unwrap();
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let layout = "[[column]]\nkind = \"primary\"\n[[column]]\nkind = \"rest\"\n";
    save(&layouts.join("sumiu.toml"), layout);
    koemawm.until(&mut painel, &seen, "the reason gone", |page| {
        shows(page, "sumiu") && !page.says(why)
    });
    std::fs::remove_file(layouts.join("sumiu.toml")).unwrap();
    koemawm.until(&mut painel, &seen, "the reason back", |page| {
        shows(page, "sumiu") && page.says(why)
    });
    assert_eq!(read(&file), start, "the folder's files write nothing");

    // the list opens with the keyboard on no row, and the first arrow puts it on the first:
    // seven down is the last of the seven
    let down: &[u32] = &[DOWN];
    let to = [&[SPACE], down, down, down, down, down, down, down];
    let text = koemawm.press(&mut painel, &to, &[ENTER], &file);
    assert_eq!(
        text,
        "# o meu arquivo\n[tiling]\ndefault_layout = \"grid\" # some dia\n"
    );
    koemawm.until(&mut painel, &seen, "the Grade, and no reason", |page| {
        shows(page, "Grade") && !page.says(why)
    });
    koemawm.state.load_config(&config);
    assert!(
        koemawm.state.config_errors.is_empty(),
        "{:?}",
        koemawm.state.config_errors
    );

    // the room and the border at their widest, in the narrow window
    for (search, key, most) in [
        ("espaco entre as janelas", "gap", 100),
        ("margem", "margin", 100),
        ("largura da borda", "border_width", 16),
    ] {
        koemawm.go(&mut painel, &seen, search);
        let text = koemawm.press(&mut painel, &[], &[END], &file);
        assert!(text.contains(&format!("{key} = {most}\n")), "{text}");
    }
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(
        window.size.w <= 700,
        "the widest room does not widen the window: {window:?}"
    );

    // the margin's Voltar ao padrão takes its key out
    let reset = "Voltar ao padrão: Margem";
    let page = koemawm.until(&mut painel, &seen, "its Voltar ao padrão lit", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });
    seen.click(page.find("button", reset).unwrap());
    koemawm.until(&mut painel, &seen, "its Voltar ao padrão off", |page| {
        page.find("button", reset).is_some_and(|reset| !reset.sensitive)
    });
    assert!(!read(&file).contains("margin"), "{}", read(&file));

    // koemaWM with the file as the Painel left it: the Tiling turned on for the first time in
    // the Área de Trabalho has the layout, the border and the margin written
    koemawm.state.load_config(&config);
    assert!(
        koemawm.state.config_errors.is_empty(),
        "{:?}",
        koemawm.state.config_errors
    );
    let ask = |koemawm: &mut Koemawm, request: &str| -> serde_json::Value {
        let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
        serde_json::from_slice(&reply).unwrap()
    };
    let reply = ask(&mut koemawm, r#"{"command":"toggle-tiling"}"#);
    assert!(reply["error"].is_null(), "{reply}");
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let areas = ask(&mut koemawm, r#"{"query":"workspaces"}"#);
    assert_eq!(areas["ok"][0]["layout"], "grid", "{areas}");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    assert_eq!(window.tile_border(), 16);
    // the default margin, 8, and the border outside the window's rectangle
    assert_eq!(window.tile().map(|tile| tile.loc.x), Some(8 + 16));
    // and a change reaches the Área already in Tiling: no border, and the window at the margin
    koemawm.go(&mut painel, &seen, "largura da borda");
    let text = koemawm.press(&mut painel, &[], &[HOME], &file);
    assert!(text.contains("border_width = 0\n"), "{text}");
    koemawm.state.load_config(&config);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    assert_eq!(window.tile_border(), 0);
    assert_eq!(window.tile().map(|tile| tile.loc.x), Some(8));
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The rules by app on the Tiling page. A rule is made from the keyboard in
/// its window and written after what the file has; koemaWM, with the file read, opens the next
/// window that matches in the Área de Trabalho the rule names. A rule of the file koemaWM leaves
/// out shows its reason on its row, is refused again in its window while it is still wrong, with
/// nothing written, and is put right there; the rules change places and go out one by one, by
/// their buttons, and the rest of the file stays.
#[test]
fn a_rule_is_made_decides_the_next_window_is_put_right_moved_and_taken_out() {
    let start = "# o meu arquivo\n[workspaces]\ninitial = 2 # duas\n";
    let (mut koemawm, mut painel, config, seen) = open_seen("regras", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koemawm.toml"), start).unwrap();
    });
    koemawm.state.load_config(&config);
    let file = config.join("koemawm.toml");
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();

    // with none yet, the card's first button is Nova regra; its window opens with the keyboard
    // on the app's text
    koemawm.go(&mut painel, &seen, "regras por aplicativo");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "the rule's window", |page| {
        page.says("Aplicativo (app_id)") && page.find("button", "Gravar").is_some()
    });
    koemawm.type_text(&mut painel, "koema");
    // a list of the rule's window, the `at`-th, opened and walked with the arrows until it says
    // `wanted`: where the keyboard starts in an open list is GTK's business
    let choose = |koemawm: &mut Koemawm, painel: &mut Painel, at: usize, wanted: &str| {
        for downs in 1..=12 {
            let page = koemawm.read(painel, &seen).window("Regra por aplicativo");
            if page.all("combo box")[at].name == wanted {
                return;
            }
            seen.click(page.all("toggle button")[at]);
            koemawm.wait(painel, Duration::from_millis(500));
            for _ in 0..downs {
                koemawm.chord(painel, &[DOWN]);
                koemawm.wait(painel, Duration::from_millis(100));
            }
            koemawm.chord(painel, &[ENTER]);
            koemawm.wait(painel, Duration::from_millis(500));
        }
        panic!("{wanted} never chosen in the list {at}");
    };
    choose(&mut koemawm, &mut painel, 0, "contém");
    choose(&mut koemawm, &mut painel, 2, "Ignorar");
    choose(&mut koemawm, &mut painel, 3, "2");
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Gravar").unwrap());
    let made = "\n[[tiling.rules]]\napp_id = { contains = \"koema\" }\naction = \"ignore\"\nworkspace = 2\n";
    let rule = "Aplicativo contém \"koema\" → Ignorar · Abrir na Área 2";
    let page = koemawm.until(&mut painel, &seen, "the rule's row, its window closed", |page| {
        page.says(rule) && !page.says("Aplicativo (app_id)")
    });
    assert_eq!(read(&file), format!("{start}{made}"));
    for button in ["Mover para cima", "Mover para baixo", "Editar", "Apagar"] {
        let button = page.find("button", &format!("{button}: {rule}")).expect(button);
        assert_eq!(
            button.sensitive,
            button.name.starts_with("Editar") || button.name.starts_with("Apagar")
        );
    }
    assert!(
        page.find("button", "Voltar ao padrão: Regras por aplicativo")
            .is_none()
    );

    // koemaWM with the file, and a second Área de Trabalho made: another Painel, whose app_id
    // the rule matches, opens ignored by the Tiling and in that Área; the first, open before
    // the rule, is neither
    koemawm.state.load_config(&config);
    assert!(
        koemawm.state.config_errors.is_empty(),
        "{:?}",
        koemawm.state.config_errors
    );
    let ask = |koemawm: &mut Koemawm, request: &str| -> serde_json::Value {
        let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
        let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
        assert!(reply["error"].is_null(), "{request}: {reply}");
        reply["ok"].clone()
    };
    // each window's Área de Trabalho and whether the Tiling ignores it
    let windows = |koemawm: &mut Koemawm| -> Vec<(serde_json::Value, bool)> {
        let windows = ask(koemawm, r#"{"query":"windows"}"#);
        let windows = windows.as_array().unwrap().iter();
        windows
            .map(|window| (window["workspace"].clone(), window["ignored"] == true))
            .collect()
    };
    ask(&mut koemawm, r#"{"command":"new-workspace"}"#);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    ask(&mut koemawm, r#"{"command":"previous-workspace"}"#);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let first = windows(&mut koemawm);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(!first[0].1, "open before the rule");
    let other_dir = runtime_dir("regras-outra");
    let other_config = other_dir.join("config/koema");
    std::fs::create_dir_all(&other_config).unwrap();
    let other_log = other_dir.join("painel.log");
    let mut other = painel_process(&mut koemawm, &other_dir, &other_config, &other_log, false, None);
    let deadline = Instant::now() + Duration::from_secs(20);
    while windows(&mut koemawm).len() < 2 {
        assert!(
            Instant::now() < deadline,
            "the other Painel's window never opened"
        );
        koemawm.wait(&mut other, Duration::from_millis(100));
        koemawm.wait(&mut painel, Duration::from_millis(100));
    }
    let both = windows(&mut koemawm);
    assert!(both.contains(&first[0]), "the first as it was: {both:?}");
    let sent = both.iter().find(|window| **window != first[0]).expect("another");
    assert!(
        sent.1 && sent.0 != first[0].0,
        "ignored, in the other Área: {both:?}"
    );
    drop(other);
    koemawm.wait(&mut painel, Duration::from_secs(1));

    // a rule of the file that koemaWM leaves out, first in it
    let wrong = "[[tiling.rules]]\ntitle = { regex = \"(\" }\naction = \"ignore\"\n";
    let with_wrong = format!("{start}\n# a errada\n{wrong}{made}");
    save(&file, &with_wrong);
    let why = "O koemaWM deixa esta regra de fora: title: a regex não é válida";
    let broken = "Título casa com a regex \"(\" → Ignorar";
    let page = koemawm.until(&mut painel, &seen, "the reason on its row", |page| {
        page.says(broken) && page.says(why) && page.says(rule)
    });
    // refused as it is, in its window, and nothing written
    seen.click(page.find("button", &format!("Editar: {broken}")).unwrap());
    let page = koemawm.until(&mut painel, &seen, "its window", |page| {
        page.find("button", "Gravar").is_some()
    });
    seen.click(page.find("button", "Gravar").unwrap());
    koemawm.until(&mut painel, &seen, "the reason in the window", |page| {
        page.says("title: a regex não é válida") && page.find("button", "Gravar").is_some()
    });
    assert_eq!(read(&file), with_wrong);
    // put right: the keyboard is on the title's text, the one in use, written over as a whole
    koemawm.type_text(&mut painel, "fim");
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Gravar").unwrap());
    let right = "Título casa com a regex \"fim\" → Ignorar";
    koemawm.until(
        &mut painel,
        &seen,
        "the rule put right, its window closed",
        |page| page.says(right) && !page.says(why) && page.find("button", "Gravar").is_none(),
    );
    let fixed = with_wrong.replace("regex = \"(\"", "regex = \"fim\"");
    assert_eq!(read(&file), fixed);

    // the second goes up, with the keyboard still on its button, which cannot go further
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", &format!("Mover para cima: {rule}")).unwrap());
    koemawm.until(&mut painel, &seen, "the rule first", |page| {
        let rows = page.names("label");
        let at = |text: &str| rows.iter().position(|label| *label == text);
        at(rule) < at(right) && at(rule).is_some()
    });
    let moved = read(&file);
    assert!(
        moved.find("contains").unwrap() < moved.find("# a errada\n[[tiling.rules]]\ntitle").unwrap(),
        "{moved}"
    );
    assert!(moved.starts_with(start), "{moved}");

    // each goes out by its button, and the file is the user's again
    for row in [rule, right] {
        let page = koemawm.read(&mut painel, &seen);
        seen.click(page.find("button", &format!("Apagar: {row}")).unwrap());
        koemawm.until(&mut painel, &seen, "the rule gone", |page| !page.says(row));
    }
    assert_eq!(read(&file).trim_end(), start.trim_end());
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Whether a label of `page` ends with `line`: a card's description, with what it says last.
fn ends_with(page: &seen::Screen, line: &str) -> bool {
    page.names("label").iter().any(|label| label.ends_with(line))
}

/// The Efeitos de Fundo page inside koemaWM, from the keyboard: a quality chosen is
/// written and koemaWM draws at it; under Automático the card says the level koemaWM chose for
/// its renderer once it has read the file; the light chosen from its list, and back by its
/// button; a quality written by hand that is not valid shows Automático with why, and is among
/// koemaWM's errors, which the faixa de erros shows.
#[test]
fn the_efeitos_page_writes_the_quality_and_the_light_and_says_the_level_koemawm_chose() {
    let (mut koemawm, mut painel, config, seen) = open_seen("efeitos", |_| {});
    let file = config.join("koemawm.toml");
    let chosen = |page: &seen::Screen, name: &str| {
        page.find("toggle button", name)
            .is_some_and(|choice| choice.chosen)
    };

    koemawm.go(&mut painel, &seen, "qualidade dos efeitos");
    // a headless koemaWM has no renderer: alto, without a reason
    koemawm.until(&mut painel, &seen, "Automático, at alto", |page| {
        chosen(page, "Automático") && ends_with(page, "Agora o automático está no nível alto.")
    });
    // as koemaWM decides for a machine without a video card
    let renderer = "llvmpipe (LLVM 21.1.8, 256 bits)";
    koemawm.state.renderer = Some(renderer.to_owned());
    koemawm.state.quality = koema_config::koemawm::Level::Low;

    let text = koemawm.press(&mut painel, &[&[RIGHT], &[RIGHT], &[RIGHT]], &[SPACE], &file);
    assert_eq!(text, "[effects]\nquality = \"low\"\n");
    koemawm.state.load_config(&config);
    let page = koemawm.until(&mut painel, &seen, "Baixo", |page| chosen(page, "Baixo"));
    assert!(
        !ends_with(&page, "escolheu.")
            && !page
                .names("label")
                .iter()
                .any(|l| l.contains("Agora o automático"))
    );

    // back to Automático: the key out, and the level once koemaWM read the file
    let text = koemawm.press(&mut painel, &[&[LEFT], &[LEFT], &[LEFT]], &[SPACE], &file);
    assert_eq!(text, "[effects]\n");
    koemawm.state.load_config(&config);
    let line = format!(
        "Agora o automático está no nível baixo: a tela é desenhada sem placa de vídeo, pelo programa {renderer}."
    );
    koemawm.until(&mut painel, &seen, &line, |page| {
        chosen(page, "Automático") && ends_with(page, &line)
    });

    // the light, from its list: the one before the default, the last
    koemawm.go(&mut painel, &seen, "direcao da luz");
    let text = koemawm.press(&mut painel, &[&[SPACE], &[END], &[UP]], &[ENTER], &file);
    assert_eq!(text, "[effects]\nlight = \"left\"\n");
    let light = |page: &seen::Screen| {
        page.inside("grid cell", "Direção da luz")
            .names("combo box")
            .first()
            .map(|name| name.to_string())
    };
    koemawm.until(&mut painel, &seen, "Da esquerda", |page| {
        light(page).as_deref() == Some("Da esquerda")
    });
    let reset = "Voltar ao padrão: Direção da luz";
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", reset).unwrap());
    let page = koemawm.until(&mut painel, &seen, "the light back", |page| {
        light(page).as_deref() == Some("De cima, à esquerda")
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[effects]\n");
    assert!(!page.find("button", reset).unwrap().sensitive);

    // by hand, a quality that is not one: Automático shown, with why, and koemaWM's error
    save(&file, "# à mão\n[effects]\nquality = \"ultra\"\n");
    let page = koemawm.until(&mut painel, &seen, "the value that is not valid", |page| {
        chosen(page, "Automático")
            && page.names("label").iter().any(|label| {
                label.starts_with("O valor no arquivo não vale:") && label.contains("\"medium\"")
            })
    });
    assert!(
        page.find("button", "Voltar ao padrão: Qualidade dos efeitos")
            .unwrap()
            .sensitive
    );
    koemawm.state.load_config(&config);
    let errors: Vec<String> = koemawm
        .state
        .config_errors
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(errors.iter().any(|error| error.contains("quality")), "{errors:?}");
    assert_eq!(painel.ended, None);
}

/// The text-size slider of the Acessibilidade page is told to a screen reader as the
/// number shown ("1.00", "1.25"), not as a percentage of its range ("1 0 porcento" was heard).
#[test]
fn the_text_size_slider_is_told_to_a_screen_reader_as_its_number() {
    let (mut koemawm, mut painel, _config, seen) = open_seen("acessibilidade-valor", |_| {});
    koemawm.go(&mut painel, &seen, "texto grande");
    let page = koemawm.until(&mut painel, &seen, "the slider", |page| {
        page.find("slider", "Texto grande").is_some()
    });
    let slider = page.find("slider", "Texto grande").unwrap();
    assert_eq!(
        seen.value_text(slider).as_deref(),
        Some("1.00"),
        "{}",
        page.dump()
    );
}

/// The Animações page from the keyboard alone, in a window narrow enough for the
/// sidebar of icons only: the animations turned off dim the other two cards, which lead back to
/// the switch; the Gênio chosen; the duration a quarter longer, none, and back by its button.
#[test]
fn the_animacoes_page_works_from_the_keyboard_in_a_narrow_window() {
    let (mut koemawm, mut painel, config, seen) = open_seen("animacoes", |_| {});
    let file = config.join("koemawm.toml");
    koemawm.narrow(&mut painel);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");

    koemawm.go(&mut painel, &seen, "animacoes ligadas");
    let switch = |page: &seen::Screen, on: bool| {
        (page.find("switch", "Animações ligadas")).is_some_and(|switch| switch.focused && switch.chosen == on)
    };
    koemawm.until(&mut painel, &seen, "the switch on, with the keyboard", |page| {
        switch(page, true)
    });
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[animations]\nenabled = false\n");
    let why = "Vale só com as animações ligadas.";
    let page = koemawm.until(&mut painel, &seen, "the two cards dimmed", |page| {
        page.all("label").iter().filter(|label| label.name == why).count() == 2
            && page
                .find("slider", "Duração das animações")
                .is_some_and(|slider| !slider.sensitive)
    });
    // the way back to the switch, which turns them on again
    seen.click(page.find("button", "Ir até lá").unwrap());
    koemawm.until(&mut painel, &seen, "the keyboard on the switch", |page| {
        switch(page, false)
    });
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, "[animations]\n");
    koemawm.until(&mut painel, &seen, "the cards back", |page| !page.says(why));

    koemawm.go(&mut painel, &seen, "animacao de minimizar");
    let text = koemawm.press(&mut painel, &[&[RIGHT]], &[SPACE], &file);
    assert_eq!(text, "[animations]\nminimize = \"genie\"\n");
    koemawm.until(&mut painel, &seen, "the Gênio chosen", |page| {
        page.find("toggle button", "Gênio")
            .is_some_and(|genie| genie.chosen && genie.focused)
    });

    koemawm.go(&mut painel, &seen, "duracao das animacoes");
    let text = koemawm.press(&mut painel, &[], &[RIGHT], &file);
    assert!(text.contains("duration_factor = 1.25"), "{text}");
    let text = koemawm.press(&mut painel, &[], &[HOME], &file);
    assert!(text.contains("duration_factor = 0.0"), "{text}");
    let reset = "Voltar ao padrão: Duração das animações";
    let page = koemawm.until(&mut painel, &seen, "its Voltar ao padrão lit", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });
    seen.click(page.find("button", reset).unwrap());
    koemawm.until(&mut painel, &seen, "its Voltar ao padrão off", |page| {
        page.find("button", reset).is_some_and(|reset| !reset.sensitive)
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[animations]\nminimize = \"genie\"\n"
    );
    assert_eq!(painel.ended, None);
}

/// The search keeps the keyboard as the window narrows under it and it moves above the page: a
/// search, which gives the keyboard to the text inside it, never has it itself.
#[test]
fn the_search_keeps_the_keyboard_as_the_window_narrows() {
    let (mut koemawm, mut painel, _, seen) = open_seen("busca-estreita", |_| {});
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.focus_on(&mut painel, &seen, SEARCH);
    koemawm.narrow(&mut painel);
    // moved: in the narrow window the search comes after the sidebar
    koemawm.until(
        &mut painel,
        &seen,
        "the search moved, with the keyboard",
        |page| {
            let nodes = page.nodes();
            let search = nodes
                .iter()
                .position(|node| node.role == "search box" && node.name == SEARCH);
            let sidebar = nodes.iter().position(|node| node.name == "Barra de Tarefas");
            search > sidebar && search.is_some_and(|at| nodes[at].focused)
        },
    );
    assert_eq!(painel.ended, None);
}

/// Claro e escuro, e o arquivo editado à mão, what the Painel writes and
/// shows: choosing claro writes it and escuro, the default, takes the line out, a comment of the
/// user's staying; claro written by hand shows chosen; and a file that is not TOML dims the
/// four cards, each saying where and why and leading to the file, until it is fixed. (The
/// colours themselves only eyes see.)
#[test]
fn the_aparencia_page_follows_the_file_edited_by_hand_and_keeps_its_comment() {
    let (mut koemawm, mut painel, config, seen) = open_seen("claro", |_| {});
    let file = config.join("appearance.toml");
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    let reset = "Voltar ao padrão: Claro ou escuro";
    // which of the two is chosen, and whether Voltar ao padrão is lit
    let scheme = |page: &seen::Screen| -> Option<(String, bool)> {
        let chosen: Vec<_> = ["Claro", "Escuro"]
            .into_iter()
            .filter(|name| page.find("toggle button", name).is_some_and(|b| b.chosen))
            .collect();
        let [chosen] = chosen[..] else { return None };
        Some((chosen.to_owned(), page.find("button", reset)?.sensitive))
    };
    let shows = |koemawm: &mut Koemawm, painel: &mut Painel, name: &str, lit: bool| {
        koemawm.until(painel, &seen, name, |page| {
            scheme(page) == Some((name.to_owned(), lit))
        })
    };

    koemawm.go(&mut painel, &seen, "claro ou escuro");
    let page = shows(&mut koemawm, &mut painel, "Escuro", false);
    seen.click(page.find("toggle button", "Claro").unwrap());
    let page = shows(&mut koemawm, &mut painel, "Claro", true);
    assert_eq!(read(), "color_scheme = \"light\"\n");
    seen.click(page.find("button", reset).unwrap());
    shows(&mut koemawm, &mut painel, "Escuro", false);
    assert_eq!(read().trim(), "");

    // a comment of the user's stays through what the Painel writes
    let comment = "# meu comentário\n";
    save(&file, &format!("{comment}color_scheme = \"light\"\n"));
    let page = shows(&mut koemawm, &mut painel, "Claro", true);
    // escuro is the default: choosing it takes the line out
    seen.click(page.find("toggle button", "Escuro").unwrap());
    shows(&mut koemawm, &mut painel, "Escuro", false);
    assert_eq!(read(), comment);
    // claro written by hand above the comment, as an editor would
    save(&file, &format!("color_scheme = \"light\"\n{comment}"));
    let page = shows(&mut koemawm, &mut painel, "Claro", true);
    seen.click(page.find("button", reset).unwrap());
    shows(&mut koemawm, &mut painel, "Escuro", false);
    assert_eq!(read(), comment);

    // a file that is not TOML: the four cards say where and why, and lead to the file
    save(&file, &format!("{comment}color_scheme = \"light\"\n[wallpaper\n"));
    let leads = |page: &seen::Screen| {
        page.all("button")
            .iter()
            .filter(|b| b.name == "Abrir o arquivo")
            .count()
    };
    let page = koemawm.until(&mut painel, &seen, "the cards dimmed", |page| leads(page) == 4);
    let whys = (page.names("label").into_iter())
        .filter(|label| label.contains("appearance.toml:3: o arquivo não é TOML válido:"))
        .count();
    assert_eq!(whys, 4, "{}", page.dump());
    // (the tree does not say the two buttons of claro ou escuro are off: the list's is)
    assert!(!page.all("combo box")[0].sensitive, "{}", page.dump());
    // fixed, the cards are back, with what the file says
    save(&file, &format!("{comment}color_scheme = \"light\"\n"));
    let page = koemawm.until(&mut painel, &seen, "the cards back", |page| leads(page) == 0);
    assert_eq!(scheme(&page), Some(("Claro".to_owned(), true)), "{}", page.dump());
    assert!(page.all("combo box")[0].sensitive);
    assert_eq!(painel.ended, None);
}

/// Papel de parede, pelo arquivo e pelo Painel, the Painel's half without its
/// windows of choosing a file and a colour: the image's button says what the file has (the
/// Plumagem, the colour alone, a file's name), the colour alone dims how the image fills and
/// leads back to the image, and the image goes back to the Plumagem keeping the rest. (The
/// fundo on the screen only eyes see.)
#[test]
fn the_papel_de_parede_cards_say_what_the_file_has_and_the_colour_alone_dims_the_mode() {
    let (mut koemawm, mut painel, config, seen) = open_seen("papel", |_| {});
    let file = config.join("appearance.toml");
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    let (alone, only, plumagem) = ("Usar só a cor", "Só a cor", "Plumagem do Koema");
    let has = |page: &seen::Screen, button: &str| page.find("button", button).is_some();
    let mode = |page: &seen::Screen| page.all("combo box")[0].sensitive;

    koemawm.go(&mut painel, &seen, "imagem do papel de parede");
    let page = koemawm.until(&mut painel, &seen, "the Plumagem", |page| has(page, plumagem));
    assert!(has(&page, alone) && mode(&page), "{}", page.dump());

    seen.click(page.find("button", alone).unwrap());
    let page = koemawm.until(&mut painel, &seen, "the colour alone", |page| has(page, only));
    assert_eq!(read(), "[wallpaper]\nimage = \"\"\n");
    assert!(!has(&page, alone) && !mode(&page), "{}", page.dump());
    assert!(page.says("Vale só com uma imagem."), "{}", page.dump());
    // and the way back to the image's card puts the keyboard on its button
    seen.click(page.find("button", "Ir até lá").unwrap());
    koemawm.until(&mut painel, &seen, "the keyboard on the image", |page| {
        page.find("button", only).is_some_and(|button| button.focused)
    });

    // an image of the user's: its name on the button, and the mode changeable again
    let image = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../koema-shell/tests/images/wallpaper.png"
    );
    save(&file, &format!("[wallpaper]\nimage = \"{image}\"\n"));
    let page = koemawm.until(&mut painel, &seen, "the image's name", |page| {
        has(page, "wallpaper.png")
    });
    assert!(mode(&page) && has(&page, alone), "{}", page.dump());
    koemawm.go(&mut painel, &seen, "como a imagem ocupa a tela");
    let text = koemawm.press(&mut painel, &[&[SPACE], &[DOWN]], &[ENTER], &file);
    assert!(text.contains("mode = \"fit\""), "{text}");
    let page = koemawm.until(&mut painel, &seen, "Ajustar", |page| {
        page.all("combo box")
            .first()
            .is_some_and(|mode| mode.name == "Ajustar")
    });

    // back to the Plumagem, the mode kept
    let reset = "Voltar ao padrão: Imagem do papel de parede";
    seen.click(page.find("button", reset).unwrap());
    let page = koemawm.until(&mut painel, &seen, "the Plumagem again", |page| {
        has(page, plumagem)
    });
    assert_eq!(read(), "[wallpaper]\nmode = \"fit\"\n");
    assert!(
        mode(&page) && !page.find("button", reset).unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// Painel de Configurações: abrir, páginas, busca e teclado, the search: the
/// pages of the sidebar in their groups, what each search finds and in which
/// order, Enter going to the first with the keyboard on its control and its page chosen in the
/// sidebar, Esc ending the search, and Claro chosen without the mouse.
#[test]
fn the_search_finds_pages_and_options_and_enter_goes_to_the_first() {
    let (mut koemawm, mut painel, config, seen) = open_seen("busca", |_| {});
    let pages = [
        "Barra de Tarefas",
        "Temas",
        "Ilha",
        "Janelas e Áreas de Trabalho",
        "Tiling",
        "Efeitos de Fundo",
        "Animações",
        "Aparência",
        "Acessibilidade",
        "Monitores",
        "Luz noturna",
        "Teclado",
        "Mouse e touchpad",
        "Atalhos",
        "Rede",
        "Bluetooth",
        "Impressoras",
        "Som",
        "Energia",
        "Usuários",
        "Data e hora",
        "Idioma",
        "Atualizações",
        "Aplicativos padrão",
        "Sobre",
    ];
    let chosen = |page: &seen::Screen| -> Vec<String> {
        (page.all("list item").into_iter())
            .filter(|row| row.chosen)
            .map(|row| row.name.clone())
            .collect()
    };
    // the window is there before the accessibility tree has its rows
    let groups = [
        "Koema Shell",
        "Janelas",
        "Aparência do compositor",
        "Teclado e atalhos",
        "Sistema",
    ];
    koemawm.until(
        &mut painel,
        &seen,
        "the sidebar's pages and groups, the first page",
        |page| {
            page.names("list item") == pages
                && chosen(page) == ["Barra de Tarefas"]
                && groups.iter().all(|group| page.says(group))
                && page.says("Aplicativos fixados")
        },
    );

    // what a search shows: each result's name, or that there is none
    let results = |page: &seen::Screen| -> Option<Vec<String>> {
        let labels = page.names("label");
        let from = labels.iter().position(|label| *label == "Resultados da busca")?;
        // the window's title comes last
        let found = &labels[from + 1..labels.len() - 1];
        Some(match found {
            [nothing] => vec![nothing.to_string()],
            found => found.iter().step_by(2).map(|name| name.to_string()).collect(),
        })
    };
    let search = |koemawm: &mut Koemawm, painel: &mut Painel, text: &str, finds: &[&str]| {
        koemawm.type_key(painel, ESC);
        koemawm.chord(painel, &[CTRL, F]);
        koemawm.type_text(painel, text);
        let page = koemawm.until(painel, &seen, text, |page| {
            results(page).is_some_and(|found| found == finds)
        });
        assert!(page.find("search box", "Buscar uma opção").unwrap().focused);
    };
    search(
        &mut koemawm,
        &mut painel,
        "monitor",
        &[
            "Monitores",
            "Alternador de Áreas de Trabalho",
            "Barras da Ilha",
            "Áreas de Trabalho ao começar",
            "Como a imagem ocupa a tela",
            "Levar o teclado à Barra de Tarefas",
            "Trazer de volta a janela minimizada",
            "Janela para o monitor da esquerda",
            "Janela para o monitor da direita",
            "Mostrar a área de trabalho",
        ],
    );
    let keyboard = [
        "Teclado",
        "Layouts do teclado",
        "Opções do teclado",
        "Levar o teclado à Barra de Tarefas",
        "Trocar o layout do teclado",
    ];
    search(&mut koemawm, &mut painel, "teclado", &keyboard);
    search(&mut koemawm, &mut painel, "xyzxyz", &["Nenhuma opção encontrada"]);
    search(&mut koemawm, &mut painel, "maximizar", &["Maximizar a janela"]);
    let colour = [
        "Borda da janela em foco",
        "Borda das janelas sem foco",
        "Borda da janela em monóculo",
        "Borda da janela flutuante",
        "Aba da janela mostrada",
        "Título da aba mostrada",
        "Imagem do papel de parede",
        "Cor do fundo",
    ];
    search(&mut koemawm, &mut painel, "cor", &colour);
    // Esc ends it: the page of before is back
    koemawm.type_key(&mut painel, ESC);
    let page = koemawm.until(&mut painel, &seen, "the search ended", |page| {
        results(page).is_none()
    });
    assert!(page.says("Aplicativos fixados"), "{}", page.dump());

    // Enter goes to the first found: an option, with the keyboard on its control
    search(
        &mut koemawm,
        &mut painel,
        "paineis",
        &["Força do Desfoque", "Claro ou escuro"],
    );
    koemawm.type_key(&mut painel, ENTER);
    let strength = "Força do Desfoque";
    let page = koemawm.until(&mut painel, &seen, "the option found", |page| {
        page.find("slider", strength).is_some_and(|slider| slider.focused)
    });
    assert_eq!(chosen(&page), ["Efeitos de Fundo"]);
    // or a page, chosen in the sidebar
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.type_text(&mut painel, "monitores");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the page found", |page| {
        chosen(page) == ["Monitores"] && results(page).is_none()
    });

    // without the mouse: from Escuro, the one in force, to Claro, and Espaço
    koemawm.go(&mut painel, &seen, "claro ou escuro");
    let file = config.join("appearance.toml");
    let text = koemawm.press(&mut painel, &[&[SHIFT, TAB]], &[SPACE], &file);
    assert_eq!(text, "color_scheme = \"light\"\n");
    koemawm.until(&mut painel, &seen, "Claro chosen, with the keyboard", |page| {
        (page.find("toggle button", "Claro")).is_some_and(|light| light.chosen && light.focused)
    });
    assert_eq!(painel.ended, None);
}

/// Monitores no modo janela: with two monitors the page says why only the
/// scale is there to change, a scale chosen from the keyboard is written and applied at once
/// with nothing to confirm and the keyboard left on its list, the page follows scales written
/// by hand, and only "Voltar ao padrão" asks, going back by itself after its 15 seconds.
#[test]
fn in_the_window_mode_the_monitores_page_changes_the_scale_alone_and_only_a_reset_asks() {
    let (mut koemawm, mut painel, config, seen) = open_seen("monitores", |_| {});
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koemawm
        .state
        .add_output("headless-2".into(), properties, mode, Transform::Normal);
    koemawm.outputs.push(second);
    let file = config.join("koemawm.toml");
    let read = || std::fs::read_to_string(&file).unwrap_or_default();
    let scales = |page: &seen::Screen| -> Vec<String> {
        ["headless-1", "headless-2"]
            .iter()
            .map(|monitor| {
                let card = page.inside("grid cell", monitor);
                // none while the page makes its cards again
                let lists = card.all("combo box");
                lists.get(2).map(|list| list.name.clone()).unwrap_or_default()
            })
            .collect()
    };
    let asks = |page: &seen::Screen| page.find("button", "Manter").is_some();
    // koemaWM reads the file as it does when it is saved, and gives each monitor's scale
    let applied = |koemawm: &mut Koemawm| -> Vec<f64> {
        koemawm.state.load_config(&config);
        let scale = |output: &Output| output.current_scale().fractional_scale();
        koemawm.outputs.iter().map(scale).collect()
    };

    koemawm.go(&mut painel, &seen, "monitores");
    let page = koemawm.until(&mut painel, &seen, "the two monitors", |page| {
        page.all("switch").len() == 2
    });
    assert!(
        page.says(
            "No modo janela os monitores são partes da janela: aqui só a escala vale. \
             Resolução, taxa de atualização, posição e desligar valem na sessão real."
        ),
        "{}",
        page.dump()
    );
    assert!(page.all("switch").iter().all(|switch| !switch.sensitive));
    for monitor in ["headless-1", "headless-2"] {
        let lists = page.inside("grid cell", monitor);
        let on: Vec<bool> = lists.all("combo box").iter().map(|l| l.sensitive).collect();
        assert_eq!(
            on,
            [false, false, true, false, false],
            "only the scale of {monitor}"
        );
    }
    assert_eq!(scales(&page), ["Automática", "Automática"]);
    assert!(!page.find("button", "Voltar ao padrão").unwrap().sensitive);

    // from the keyboard: the first Tab is on the first monitor's scale, the next on the second's
    koemawm.type_key(&mut painel, TAB);
    koemawm.press(
        &mut painel,
        &[&[SPACE], &[DOWN], &[DOWN], &[DOWN]],
        &[ENTER],
        &file,
    );
    let page = koemawm.until(&mut painel, &seen, "the first at 1,5×", |page| {
        scales(page) == ["1,5×", "Automática"]
    });
    assert!(
        page.find("toggle button", "1,5×").unwrap().focused,
        "the keyboard still on the list:\n{}",
        page.dump()
    );
    assert!(!asks(&page), "a scale is not asked about");
    assert_eq!(applied(&mut koemawm), [1.5, 1.0]);
    koemawm.type_key(&mut painel, TAB);
    koemawm.press(&mut painel, &[&[SPACE], &[DOWN], &[DOWN]], &[ENTER], &file);
    let page = koemawm.until(&mut painel, &seen, "the second at 1,25×", |page| {
        scales(page) == ["1,5×", "1,25×"]
    });
    assert!(page.find("toggle button", "1,25×").unwrap().focused);
    assert!(!asks(&page));
    assert_eq!(applied(&mut koemawm), [1.5, 1.25]);

    // the scales written by hand in the file
    let by_hand = read()
        .replace("scale = 1.5", "scale = 2")
        .replace("scale = 1.25", "scale = 1");
    // a koemaWM that takes too long to answer what the Painel asks at the file's change: the
    // page asks again by itself and shows the file's scales
    koemawm.unanswered(&mut painel, &file, &by_hand);
    assert_eq!(applied(&mut koemawm), [2.0, 1.0]);
    let page = koemawm.until(&mut painel, &seen, "the scales of the file", |page| {
        scales(page) == ["2×", "1×"]
    });

    // back to the default: applied, asked about and, with no answer, undone
    seen.click(page.find("button", "Voltar ao padrão").unwrap());
    let question = |page: &seen::Screen| -> String {
        let said = page.all("label").into_iter().map(|label| label.name.clone());
        said.filter(|said| said.starts_with("Manter esta configuração? Sem resposta"))
            .collect()
    };
    // the question counts down each second: one reading each, and no torn one has all three
    let page = koemawm.until_once(&mut painel, &seen, "the question", |page| {
        asks(page) && !question(page).is_empty() && scales(page) == ["Automática", "Automática"]
    });
    let first = question(&page);
    assert_eq!(applied(&mut koemawm), [1.0, 1.0]);
    koemawm.until_once(&mut painel, &seen, "the countdown", |page| {
        let later = question(page);
        !later.is_empty() && later != first
    });
    // its 15 seconds from the click
    let undone = Duration::from_secs(25);
    koemawm.until_within(&mut painel, &seen, undone, "the scales from before", |page| {
        !asks(page) && scales(page) == ["2×", "1×"]
    });
    assert_eq!(applied(&mut koemawm), [2.0, 1.0]);
}

/// Makes the Painel of the test wait a minute, not 15 seconds, for an answer to "Manter esta
/// configuração?". The question runs on the Painel's own clock, which the load of the machine can
/// run past while the test is still reading the page, and the page is then back as it was. That
/// the question ends after its time is tested with a clock of its own in `widget_data`.
fn write_confirmation(runtime_dir: &Path) {
    std::fs::write(runtime_dir.join("confirmation-secs"), "60").unwrap();
}

/// The Rotação list of the Monitores page in the real session, from the keyboard in a
/// narrow window: 90° is written and applied and asks "Manter esta configuração?"; with no
/// answer the file and the monitor go back by themselves.
#[test]
fn the_monitores_rotation_list_asks_to_keep_and_goes_back_in_a_narrow_window() {
    let (mut koemawm, mut painel, config, seen) = open_seen("monitores-rotacao", write_confirmation);
    // the real session: the page offers rotation there, not in the window mode
    koemawm.state.window_mode = false;
    let file = config.join("koemawm.toml");
    koemawm.narrow(&mut painel);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    let turns = |page: &seen::Screen| -> Vec<String> {
        let card = page.inside("grid cell", "headless-1");
        card.all("combo box")
            .iter()
            .map(|list| list.name.clone())
            .collect()
    };
    let asks = |page: &seen::Screen| page.find("button", "Manter").is_some();

    koemawm.go(&mut painel, &seen, "monitores");
    let page = koemawm.until(&mut painel, &seen, "the monitor's five lists", |page| {
        turns(page).len() == 5
    });
    assert_eq!(turns(&page)[3], "Normal");
    assert!(page.inside("grid cell", "headless-1").all("combo box")[3].sensitive);

    // resolution, refresh rate, scale, then rotation (and the mirror list after it)
    for _ in 0..4 {
        koemawm.type_key(&mut painel, TAB);
    }
    let text = koemawm.press(&mut painel, &[&[SPACE], &[DOWN]], &[ENTER], &file);
    assert!(text.contains("rotation = 90"), "{text}");
    let page = koemawm.until(&mut painel, &seen, "90° asked about", |page| {
        asks(page) && turns(page).get(3).is_some_and(|turn| turn == "90°")
    });
    assert!(
        page.find("toggle button", "90°").unwrap().focused,
        "{}",
        page.dump()
    );
    koemawm.state.load_config(&config);
    let output = koemawm.outputs[0].clone();
    assert_eq!(output.current_transform(), Transform::_270);
    assert_eq!(
        koemawm.state.space.output_geometry(&output).unwrap().size,
        (1080, 700).into(),
        "the 700 x 1080 monitor, turned"
    );

    // its minute (see [`write_confirmation`])
    let undone = Duration::from_secs(70);
    koemawm.until_within(&mut painel, &seen, undone, "the rotation from before", |page| {
        !asks(page) && turns(page).get(3).is_some_and(|turn| turn == "Normal")
    });
    koemawm.state.load_config(&config);
    assert_eq!(output.current_transform(), Transform::Normal);
    assert_eq!(painel.ended, None);
}

/// The Espelhar list of the Monitores page in the real session with two monitors, from
/// the keyboard in a narrow window: the second mirroring the first is written and applied and
/// asks "Manter esta configuração?"; the mirror's scale list is off and says why; with no answer
/// the file and the monitors go back by themselves.
#[test]
fn the_monitores_mirror_list_asks_to_keep_and_goes_back_in_a_narrow_window() {
    let (mut koemawm, mut painel, config, seen) = open_seen("monitores-espelho", write_confirmation);
    koemawm.state.window_mode = false;
    // before the second monitor is there: the window is then on the one made narrow
    koemawm.narrow(&mut painel);
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koemawm
        .state
        .add_output("headless-2".into(), properties, mode, Transform::Normal);
    koemawm.outputs.push(second.clone());
    let file = config.join("koemawm.toml");
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // each card's lists: resolution, refresh rate, scale, rotation, mirror
    let lists = |page: &seen::Screen, monitor: &str| -> Vec<(String, bool)> {
        let card = page.inside("grid cell", monitor);
        card.all("combo box")
            .iter()
            .map(|list| (list.name.clone(), list.sensitive))
            .collect()
    };
    let asks = |page: &seen::Screen| page.find("button", "Manter").is_some();

    koemawm.go(&mut painel, &seen, "monitores");
    let page = koemawm.until(&mut painel, &seen, "two cards of five lists", |page| {
        lists(page, "headless-1").len() == 5 && lists(page, "headless-2").len() == 5
    });
    for monitor in ["headless-1", "headless-2"] {
        assert_eq!(lists(&page, monitor)[4], ("Não".to_owned(), true), "{monitor}");
    }

    // every control of the first card, then those of the second up to its Espelhar list
    for _ in 0..12 {
        koemawm.type_key(&mut painel, TAB);
    }
    let text = koemawm.press(&mut painel, &[&[SPACE], &[DOWN]], &[ENTER], &file);
    assert!(text.contains("mirror = "), "{text}");
    let page = koemawm.until(&mut painel, &seen, "the mirror asked about", |page| {
        asks(page)
            && (lists(page, "headless-2").get(4)).is_some_and(|list| list.0.starts_with("Koema Headless"))
    });
    assert!(
        page.inside("grid cell", "headless-2")
            .find("toggle button", "Koema Headless (headless-1)")
            .unwrap()
            .focused,
        "{}",
        page.dump()
    );
    // its scale is off and says why; the other monitor keeps its lists
    assert!(!lists(&page, "headless-2")[2].1, "{}", page.dump());
    assert!(lists(&page, "headless-1")[2].1);
    assert!(
        page.says("Espelho de Koema Headless: não tem escala nem lugar próprios."),
        "{}",
        page.dump()
    );
    koemawm.state.load_config(&config);
    assert_eq!(koemawm.state.mirrors, vec![second.clone()]);
    assert_eq!(koemawm.state.space.outputs().count(), 1);

    // its minute (see [`write_confirmation`])
    let undone = Duration::from_secs(70);
    koemawm.until_within(&mut painel, &seen, undone, "the monitors from before", |page| {
        !asks(page) && (lists(page, "headless-2").get(4)).is_some_and(|list| list.0 == "Não")
    });
    koemawm.state.load_config(&config);
    assert!(koemawm.state.mirrors.is_empty());
    assert_eq!(koemawm.state.space.outputs().count(), 2);
    assert_eq!(painel.ended, None);
}

/// A monitor plugged in while the Monitores page is open gets its card, and a mode changed
/// outside the Painel shows in its list, with no leaving and coming back.
#[test]
fn the_monitores_page_follows_a_monitor_plugged_in_while_it_is_open() {
    let (mut koemawm, mut painel, _config, seen) = open_seen("monitores-ligado", |_| {});
    koemawm.state.window_mode = false;
    koemawm.go(&mut painel, &seen, "monitores");
    let lists = |page: &seen::Screen, monitor: &str| page.inside("grid cell", monitor).all("combo box").len();
    koemawm.until(&mut painel, &seen, "the first monitor's card", |page| {
        lists(page, "headless-1") == 5
    });
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "7".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koemawm
        .state
        .add_output("headless-7".into(), properties, mode, Transform::Normal);
    koemawm.outputs.push(second);
    koemawm.until_within(
        &mut painel,
        &seen,
        Duration::from_secs(10),
        "the new card",
        |page| lists(page, "headless-7") == 5,
    );
    assert_eq!(painel.ended, None);
}

/// A koemaWM that takes too long to answer what the Painel asks at a file's change: the Mouse e
/// touchpad page, then the Atalhos page, asks again by itself and shows the window mode again,
/// not what it shows outside koemaWM, as the Monitores page does.
#[test]
fn the_mouse_and_atalhos_pages_ask_again_a_koemawm_that_did_not_answer() {
    let (mut koemawm, mut painel, config, seen) = open_seen("perguntar-de-novo", |_| {});
    let file = config.join("koemawm.toml");
    let window_mode =
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.";
    let outside = "Fora do koemaWM não dá para saber se há touchpad: abra o Painel na sessão do KoemaOS.";
    koemawm.search(&mut painel, &seen, "mouse e touchpad");
    koemawm.until(&mut painel, &seen, "the window mode's why", |page| {
        page.says(window_mode)
    });
    koemawm.unanswered(&mut painel, &file, "[mouse]\nspeed = 0.5\n");
    koemawm.until(&mut painel, &seen, "the window mode's why again", |page| {
        page.says(window_mode) && !page.says(outside)
    });

    koemawm.go(&mut painel, &seen, "atalhos");
    // "Mod+Up" outside koemaWM
    let alt = |page: &seen::Screen| page.find("button", "Alt+Up").is_some();
    koemawm.until(&mut painel, &seen, "the window mode's Alt", alt);
    koemawm.unanswered(&mut painel, &file, "[mouse]\nspeed = 0.25\n");
    koemawm.until(&mut painel, &seen, "the window mode's Alt again", alt);
    assert_eq!(painel.ended, None);
}

impl Koemawm {
    /// Saves `text` to `file` and leaves the Painel's questions at the change unanswered for
    /// longer than it waits.
    fn unanswered(&mut self, painel: &mut Painel, file: &Path, text: &str) {
        save(file, text);
        thread::sleep(Duration::from_secs(2));
        assert!(painel.given_up() > 0, "the Painel gave up on no question");
    }
}

/// Painel de Configurações fora do koemaWM: with no canal de consultas the
/// Painel opens on the Barra de Tarefas page with the defaults, says on the pages that need
/// koemaWM that it is outside it, and still writes what is chosen.
#[test]
fn outside_koemawm_the_pages_say_so_and_a_choice_is_still_written() {
    let seen = Seen::start("fora");
    let (mut koemawm, mut painel, config, _) = open_where("fora", false, Some(&seen), |_| {});
    // the window is there before the accessibility tree has its rows
    let page = koemawm.until(&mut painel, &seen, "the Barra de Tarefas page", |page| {
        page.find("list item", "Barra de Tarefas")
            .is_some_and(|item| item.chosen)
    });
    assert!(page.says("24 horas, com a data"), "{}", page.dump());
    assert_eq!(std::fs::read_dir(&config).unwrap().count(), 0, "no file yet");

    koemawm.go(&mut painel, &seen, "mouse");
    let why = "Fora do koemaWM não dá para saber se há touchpad: abra o Painel na sessão do KoemaOS.";
    let page = koemawm.until(&mut painel, &seen, "the touchpad's why", |page| page.says(why));
    let told = page.all("label").iter().filter(|l| l.name == why).count();
    assert_eq!(told, 6, "each card of the touchpad:\n{}", page.dump());
    assert!(!page.find("switch", "Toque para clicar").unwrap().sensitive);
    let mouse = page.find("switch", "Rolagem natural do mouse").unwrap();
    assert!(mouse.sensitive, "the mouse's are not dimmed");

    koemawm.go(&mut painel, &seen, "atalhos");
    let page = koemawm.until(&mut painel, &seen, "the shortcuts", |page| {
        page.find("button", "Mod+Up").is_some()
    });
    koemawm.shows(&mut painel, &seen, "Maximizar a janela", "Mod+Up", None);
    let top = "Fora do koemaWM: as combinações aparecem como o arquivo as guarda, com Mod";
    assert!(
        page.all("label").iter().any(|l| l.name.starts_with(top)),
        "{}",
        page.dump()
    );

    koemawm.go(&mut painel, &seen, "qualidade dos efeitos");
    let level = "Fora do koemaWM não dá para saber qual nível o automático escolheu.";
    koemawm.until(&mut painel, &seen, "the quality's level not known", |page| {
        page.names("label").iter().any(|label| label.ends_with(level))
    });

    koemawm.go(&mut painel, &seen, "monitores");
    let only = "Fora do koemaWM o Painel de Configurações não sabe quais monitores há: \
                esta página só vale dentro dele.";
    let page = koemawm.until(&mut painel, &seen, "the notice", |page| page.says(only));
    assert!(
        page.all("switch").is_empty() && page.all("combo box").is_empty(),
        "no card of a monitor:\n{}",
        page.dump()
    );

    koemawm.go(&mut painel, &seen, "aparencia");
    let page = koemawm.until(&mut painel, &seen, "Claro", |page| {
        page.find("toggle button", "Claro").is_some()
    });
    seen.click(page.find("toggle button", "Claro").unwrap());
    koemawm.until(&mut painel, &seen, "Claro chosen", |page| {
        page.find("toggle button", "Claro")
            .is_some_and(|claro| claro.chosen)
    });
    let appearance = std::fs::read_to_string(config.join("appearance.toml")).unwrap();
    assert!(appearance.contains("color_scheme = \"light\""), "{appearance}");
    assert_eq!(painel.ended, None);
}

/// The arrows go from one choice of a group to the next and stop at its ends, choosing nothing.
#[test]
fn the_arrows_move_between_the_choices_of_a_group() {
    let (mut koemawm, mut painel, config, seen) = open_seen("setas", |_| {});
    koemawm.go(&mut painel, &seen, "aparencia");
    let focused = |page: &seen::Screen, name: &str| {
        page.find("toggle button", name)
            .is_some_and(|choice| choice.focused)
    };
    koemawm.until(&mut painel, &seen, "the keyboard on Claro", |page| {
        focused(page, "Claro")
    });
    for (key, choice) in [
        (RIGHT, "Escuro"),
        (RIGHT, "Escuro"),
        (LEFT, "Claro"),
        (LEFT, "Claro"),
    ] {
        koemawm.type_key(&mut painel, key);
        koemawm.until(&mut painel, &seen, choice, |page| focused(page, choice));
    }
    assert_eq!(std::fs::read_dir(&config).unwrap().count(), 0, "nothing chosen");
}

/// The search: an option found on a long page that was never shown is
/// brought into view, where its highlight is seen, not left below the window's end.
#[test]
fn an_option_found_far_down_a_page_never_shown_is_brought_into_view() {
    let (mut koemawm, mut painel, _, seen) = open_seen("a-vista", |_| {});
    koemawm.go(&mut painel, &seen, "maximizar");
    let recorder = |page: &seen::Screen| {
        let card = page.inside("grid cell", "Maximizar a janela");
        card.all("button").get(1).map(|&button| button.clone())
    };
    let page = koemawm.until(&mut painel, &seen, "the card of the option", |page| {
        recorder(page).is_some_and(|recorder| recorder.focused)
    });
    koemawm.wait(&mut painel, Duration::from_millis(500));
    let (top, bottom) = seen.top_and_bottom(&recorder(&page).unwrap());
    let (_, end) = seen.top_and_bottom(page.all("window")[0]);
    assert!(
        0 <= top && bottom <= end,
        "from {top} to {bottom} in a window of {end}"
    );
}

impl Koemawm {
    /// Presses Tab until the keyboard is on the `role` named `name`, which comes after it.
    fn tab_to(&mut self, painel: &mut Painel, seen: &Seen, role: &str, name: &str) {
        self.tab_until(painel, seen, &[TAB], role, name);
    }

    /// [`Koemawm::tab_to`] something before, with Shift+Tab.
    fn back_to(&mut self, painel: &mut Painel, seen: &Seen, role: &str, name: &str) {
        self.tab_until(painel, seen, &[SHIFT, TAB], role, name);
    }

    fn tab_until(&mut self, painel: &mut Painel, seen: &Seen, chord: &[u32], role: &str, name: &str) {
        // where the keyboard is: the place in the tree and the name of what has it
        let on = |page: &seen::Screen| -> Vec<(usize, String)> {
            let nodes = page.nodes().iter().enumerate();
            nodes
                .filter(|(_, node)| node.focused)
                .map(|(i, node)| (i, node.name.clone()))
                .collect()
        };
        let mut page = self.read(painel, seen);
        for _ in 0..40 {
            if page.find(role, name).is_some_and(|node| node.focused) {
                return;
            }
            // the next key only once this one moved the keyboard, or one more would go past
            let before = on(&page);
            self.chord(painel, chord);
            page = self.until(painel, seen, "the keyboard moved by the key", |page| {
                on(page) != before
            });
        }
        panic!(
            "the keys never reached {role} {name:?}:\n{}",
            seen.screen().dump()
        );
    }
}

/// The Ilha page's preview, as the Widgets it draws in order, each once.
fn preview(page: &seen::Screen) -> Vec<&'static str> {
    // the samples are shown nowhere else on the page
    let mut drawn: Vec<&'static str> = (page.nodes().iter())
        .filter_map(|node| match (node.role.as_str(), node.name.as_str()) {
            ("toggle button", name) if name.starts_with("Área de Trabalho") => Some("workspaces"),
            ("label", name) if name.contains(':') && name.contains('\n') => Some("clock"),
            ("label", name) if name.starts_with("Relatório") => Some("title"),
            ("label", name) if name.starts_with("Águas de Março") => Some("media"),
            ("button", "Volume") => Some("volume"),
            ("button", "br") => Some("keyboard"),
            _ => None,
        })
        .collect();
    drawn.dedup();
    drawn
}

const ILHA: &str = "# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\nleft = [\"workspaces\", \"clock\"] # first\nright = [\"volume\"]\n";

/// The bars of the `island.toml` in `config`, by the names in their Zonas.
fn zonas(config: &Path) -> Vec<[Vec<String>; 3]> {
    let island = koema_config::load(config, &koema_config::island::Island::default());
    assert_eq!(island.errors, vec![]);
    (island.config.bars.into_iter())
        .map(|bar| [bar.left, bar.center, bar.right])
        .collect()
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// The Painel of `config` wrote no error to its log: nothing refused, no GTK complaint.
fn log_clean(config: &Path) {
    let log = std::fs::read_to_string(config.join("../../painel.log")).unwrap();
    let wrong = ["panicked", "CRITICAL", "não foi gravad"];
    assert!(!wrong.iter().any(|w| log.contains(w)), "the Painel's log:\n{log}");
}

/// The Ilha page's Zonas: inside koemaWM, the page shows the bar of the
/// file and its preview; from the keyboard alone a Widget moves up and down in its Zona and
/// across to the next, keeping the keyboard, is added from a Zona's list and taken out; the
/// buttons with nowhere to go are dimmed; each change is written keeping the file's comments,
/// and the preview follows.
#[test]
fn the_ilha_page_moves_adds_and_takes_out_widgets_from_the_keyboard() {
    let (mut koemawm, mut painel, config, seen) = open_seen("ilha-zonas", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    let comments_kept = |text: &str| {
        assert!(
            text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\n"),
            "{text}"
        );
        assert!(text.contains("] # first\n"), "{text}");
    };
    koemawm.go(&mut painel, &seen, "ilha");
    let page = koemawm.until(&mut painel, &seen, "the Ilha page", |page| {
        page.find("group", "Barra “desk”").is_some()
    });
    assert!(page.find("list item", "Ilha").unwrap().chosen);
    assert_eq!(preview(&page), ["workspaces", "clock", "volume"]);
    let rows = |page: &seen::Screen, zone: &str| -> Vec<String> {
        let list = page.inside("list", zone);
        list.names("list item").into_iter().map(str::to_owned).collect()
    };
    assert_eq!(rows(&page, "Esquerda"), ["Áreas de Trabalho", "Relógio"]);
    assert_eq!(rows(&page, "Centro"), Vec::<String>::new());
    assert_eq!(rows(&page, "Direita"), ["Volume"]);
    // nowhere to go: up from the first Zona's first, down from the last Zona's last
    let lit = |page: &seen::Screen, name: &str| page.find("button", name).unwrap().sensitive;
    assert!(!lit(&page, "Mover para cima: Áreas de Trabalho"));
    assert!(!lit(&page, "Mover para baixo: Volume"));
    assert!(lit(&page, "Mover para cima: Relógio"));

    // up in its Zona: the keyboard stays on the row, on "down" where "up" is dimmed now
    koemawm.tab_to(&mut painel, &seen, "button", "Mover para cima: Relógio");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[strings(&["clock", "workspaces"]), vec![], strings(&["volume"])]]
    );
    let page = koemawm.until(&mut painel, &seen, "the clock first", |page| {
        preview(page) == ["clock", "workspaces", "volume"]
    });
    assert!(
        page.find("button", "Mover para baixo: Relógio").unwrap().focused,
        "{}",
        page.dump()
    );

    // down from a Zona's last to the start of the next, twice, the keyboard following it
    koemawm.tab_to(
        &mut painel,
        &seen,
        "button",
        "Mover para baixo: Áreas de Trabalho",
    );
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[
            strings(&["clock"]),
            strings(&["workspaces"]),
            strings(&["volume"])
        ]]
    );
    let page = koemawm.until(&mut painel, &seen, "the Áreas in the centre", |page| {
        rows(page, "Centro") == ["Áreas de Trabalho"]
    });
    assert!(
        page.find("button", "Mover para baixo: Áreas de Trabalho")
            .unwrap()
            .focused
    );
    koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(
        zonas(&config),
        [[strings(&["clock"]), vec![], strings(&["workspaces", "volume"])]]
    );
    // and up from a Zona's first to the end of the one before
    koemawm.until(&mut painel, &seen, "the Áreas on the right", |page| {
        rows(page, "Direita") == ["Áreas de Trabalho", "Volume"]
    });
    koemawm.back_to(&mut painel, &seen, "button", "Mover para cima: Áreas de Trabalho");
    koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(
        zonas(&config),
        [[
            strings(&["clock"]),
            strings(&["workspaces"]),
            strings(&["volume"])
        ]]
    );
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_millis(500));
    assert_eq!(
        zonas(&config),
        [[strings(&["clock", "workspaces"]), vec![], strings(&["volume"])]]
    );

    // a Widget added to a Zona, from its list
    koemawm.tab_to(
        &mut painel,
        &seen,
        "toggle button",
        "Acrescentar um Widget: Centro",
    );
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "the list of Widgets", |page| {
        page.find("button", "Título da janela ativa").is_some()
    });
    koemawm.tab_to(&mut painel, &seen, "button", "Título da janela ativa");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[
            strings(&["clock", "workspaces"]),
            strings(&["window_title"]),
            strings(&["volume"])
        ]]
    );
    koemawm.until(&mut painel, &seen, "the title in the preview", |page| {
        preview(page) == ["clock", "workspaces", "title", "volume"]
    });

    // and taken out
    koemawm.tab_to(&mut painel, &seen, "button", "Tirar da zona: Volume");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(
        zonas(&config),
        [[
            strings(&["clock", "workspaces"]),
            strings(&["window_title"]),
            vec![]
        ]]
    );
    let page = koemawm.until(&mut painel, &seen, "no volume", |page| {
        preview(page) == ["clock", "workspaces", "title"]
    });
    assert_eq!(rows(&page, "Direita"), Vec::<String>::new());
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The Ilha page's bars: inside koemaWM, from the keyboard, a bar's width,
/// its monitor (koemaWM's, written as koemaWM tells it), the letters of its title (a Widget of
/// its own made for them) and its name are chosen, a bar is added and taken out, each keeping the
/// file's comments; the page follows the file saved under it, is dimmed with a way to the file
/// while the file is not TOML, and goes back to the default Ilha only once asked.
#[test]
fn the_ilha_page_changes_the_bars_and_follows_the_file() {
    let written =
        "# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\ncenter = [\"window_title\"] # the title\n";
    let (mut koemawm, mut painel, config, seen) = open_seen("ilha-barras", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), written).unwrap();
    });
    let file = config.join("island.toml");
    let comments_kept = |text: &str| {
        assert!(
            text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \""),
            "{text}"
        );
        assert!(text.contains("] # the title\n"), "{text}");
    };
    let bars = || {
        let island = koema_config::load(&config, &koema_config::island::Island::default());
        assert_eq!(island.errors, vec![]);
        island.config
    };
    koemawm.go(&mut painel, &seen, "barras da ilha");
    koemawm.until(&mut painel, &seen, "the name of the bar", |page| {
        page.find("text box", "Nome da barra")
            .is_some_and(|name| name.focused)
    });

    // the width
    koemawm.tab_to(&mut painel, &seen, "toggle button", "Inteira");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert_eq!(bars().bars[0].width, koema_config::island::Width::Full);

    // the monitor koemaWM has, by what it tells of it; then every monitor again
    koemawm.tab_to(&mut painel, &seen, "checkbox", "Koema Headless");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    comments_kept(&text);
    assert!(
        text.contains(r#"monitors = [{ make = "Koema", model = "Headless", serial = "1" }]"#),
        "{text}"
    );
    koemawm.back_to(&mut painel, &seen, "checkbox", "Todos os monitores");
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert!(!text.contains("monitors"), "{text}");
    // in force, checked and not dimmed; it goes only by choosing a monitor, so a click keeps it
    let all = |page: &seen::Screen| page.find("checkbox", "Todos os monitores").cloned();
    let page = koemawm.until(&mut painel, &seen, "every monitor", |page| {
        all(page).is_some_and(|all| all.chosen)
    });
    assert!(all(&page).unwrap().sensitive, "{}", page.dump());
    let at = koemawm.point(&seen, &page, "checkbox", "Todos os monitores", 0.5);
    assert_eq!(koemawm.drag(&mut painel, at, at, &file), text, "a click");
    let page = koemawm.read(&mut painel, &seen);
    assert!(all(&page).is_some_and(|all| all.chosen), "{}", page.dump());

    // the letters of the title: a Widget of its own, which the Zona cites
    koemawm.tab_to(&mut painel, &seen, "spin button", "Letras do título");
    let text = koemawm.press(&mut painel, &[], &[UP], &file);
    comments_kept(&text);
    let island = bars();
    assert_eq!(island.bars[0].center, ["window_title_1"]);
    assert_eq!(
        island.widget("window_title_1"),
        Some(koema_config::island::Widget::WindowTitle { max_length: 51 })
    );
    koemawm.until(&mut painel, &seen, "the letters kept", |page| {
        page.find("spin button", "Letras do título")
            .is_some_and(|spin| spin.focused)
    });

    // the bar's name, with the comments inside it
    koemawm.back_to(&mut painel, &seen, "text box", "Nome da barra");
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "office");
    let text = koemawm.press(&mut painel, &[], &[ENTER], &file);
    comments_kept(&text);
    assert!(text.contains("name = \"office\"\n"), "{text}");

    // a bar added with a name, and taken out
    koemawm.tab_to(&mut painel, &seen, "text box", "Nome da nova barra");
    koemawm.type_text(&mut painel, "extra");
    let text = koemawm.press(&mut painel, &[], &[ENTER], &file);
    comments_kept(&text);
    assert!(text.contains("\n[[bar]]\nname = \"extra\"\n"), "{text}");
    let page = koemawm.until(&mut painel, &seen, "the new bar", |page| {
        page.find("group", "Barra “extra”").is_some()
    });
    // the second bar's
    let remove = page
        .all("button")
        .into_iter()
        .filter(|b| b.name == "Tirar a barra")
        .nth(1);
    seen.click(remove.unwrap());
    // asked first: Tab from Cancelar to the yes
    koemawm.until(&mut painel, &seen, "the question", |page| {
        page.says("Tirar a barra “extra”?")
    });
    koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    koemawm.until(&mut painel, &seen, "the bar taken out", |page| {
        page.find("group", "Barra “extra”").is_none()
    });
    let names: Vec<String> = bars().bars.into_iter().map(|bar| bar.name).collect();
    assert_eq!(names, ["office"]);
    comments_kept(&std::fs::read_to_string(&file).unwrap());

    // saved by hand under the page
    save(&file, "[[bar]]\nname = \"hand\"\nright = [\"clock\"]\n");
    koemawm.wait(&mut painel, Duration::from_millis(500));
    let page = koemawm.until(&mut painel, &seen, "the bar of the file", |page| {
        page.find("group", "Barra “hand”").is_some()
    });
    assert_eq!(preview(&page), ["clock"]);

    // a file that is not TOML: dimmed, with why and a way to it
    save(&file, "[[bar]\nname = \"hand\"\n");
    koemawm.wait(&mut painel, Duration::from_millis(500));
    let page = koemawm.until(&mut painel, &seen, "the file in error", |page| {
        page.find("button", "Abrir o arquivo").is_some()
    });
    let why = "O arquivo tem um erro e não é mudado até ser corrigido:";
    assert!(
        page.all("label").iter().any(|label| label.name.starts_with(why)),
        "{}",
        page.dump()
    );
    // (the tree does not say a list's card is dimmed: its button to the file tells)
    assert!(
        !page
            .find("button", "Voltar ao padrão: Barras da Ilha")
            .unwrap()
            .sensitive
    );

    // back to the default, only once asked
    let mine = "# mine\n[[bar]]\nname = \"hand\"\nright = [\"clock\"]\n\n[widget.short]\ntype = \"clock\"\n";
    save(&file, mine);
    koemawm.wait(&mut painel, Duration::from_millis(500));
    let reset = "Voltar ao padrão: Barras da Ilha";
    koemawm.until(&mut painel, &seen, "the file fixed", |page| {
        page.find("button", reset).is_some_and(|reset| reset.sensitive)
    });
    // from the keyboard: the card's button, then Cancelar, which has the keyboard
    let asked = |koemawm: &mut Koemawm, painel: &mut Painel| {
        koemawm.go(painel, &seen, "barras da ilha");
        koemawm.back_to(painel, &seen, "button", reset);
        koemawm.type_key(painel, SPACE);
        koemawm.until(painel, &seen, "the question", |page| {
            page.says("Voltar a Ilha ao padrão?")
                && page.find("button", "Cancelar").is_some_and(|b| b.focused)
        });
    };
    asked(&mut koemawm, &mut painel);
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "the question gone", |page| {
        !page.says("Voltar a Ilha ao padrão?")
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine, "not asked yet");
    asked(&mut koemawm, &mut painel);
    koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    koemawm.until(&mut painel, &seen, "the default Ilha", |page| {
        page.find("group", "Barra “main”").is_some()
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("[[bar]]"), "{text}");
    assert!(text.contains("[widget.short]"), "{text}");
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Outside koemaWM the Ilha page still shows the bars and their
/// monitors, with the choice of monitors dimmed and why.
#[test]
fn outside_koemawm_the_monitors_of_a_bar_are_dimmed_with_the_reason() {
    let seen = Seen::start("ilha-fora");
    let (mut koemawm, mut painel, _, _) = open_where("ilha-fora", false, Some(&seen), |runtime_dir| {
        let text = "[[bar]]\nname = \"laptop\"\nmonitors = [{ connector = \"eDP-1\" }]\n";
        std::fs::write(runtime_dir.join("config/koema/island.toml"), text).unwrap();
    });
    koemawm.go(&mut painel, &seen, "ilha");
    let why = "Fora do koemaWM o Painel de Configurações não sabe quais monitores há: os \
               monitores de uma barra se escolhem dentro dele.";
    let page = koemawm.until(&mut painel, &seen, "the reason", |page| page.says(why));
    let monitor = page.find("checkbox", "eDP-1").unwrap();
    assert!(monitor.chosen && !monitor.sensitive, "{}", page.dump());
    assert!(!page.find("checkbox", "Todos os monitores").unwrap().sensitive);
    // the rest of the bar is not
    assert!(page.find("toggle button", "Inteira").unwrap().sensitive);
}

/// [`open_seen`] with the questions the Painel asks koemaWM as its window opens left
/// unanswered: koemaWM turns, but takes no question until the window has the keyboard. Given
/// once the Atalhos page shows that the Painel asked again and was answered.
fn open_unanswered(name: &str, prepare: impl FnOnce(&Path)) -> (Koemawm, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    prepare(&runtime_dir);
    let log = runtime_dir.join("painel.log");
    let mut koemawm = Koemawm::new();
    koemawm.state.window_mode = true;
    let mut painel = painel(&mut koemawm, &runtime_dir, &config, &log, true, Some(&seen));
    let socket = painel.socket.take();
    koemawm.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    painel.socket = socket;
    assert!(painel.given_up() > 0, "the Painel gave up on no question");
    koemawm.go(&mut painel, &seen, "atalhos");
    koemawm.until(
        &mut painel,
        &seen,
        "the window mode's Alt, once answered",
        |page| page.find("button", "Alt+Up").is_some(),
    );
    (koemawm, painel, config, seen)
}

/// When the question of the window's opening goes unanswered, once the
/// Painel asks again and is answered the note of "Todos os atalhos" is the window mode's, and
/// the Teclado and Mouse e touchpad pages say what koemaWM answered too.
#[test]
fn after_an_unanswered_opening_the_atalhos_note_is_the_window_modes() {
    let (mut koemawm, mut painel, config, seen) = open_unanswered("abertura-nota", |_| {});
    let note = "No modo janela os atalhos usam Alt onde a sessão real usa Super";
    let page = koemawm.read(&mut painel, &seen);
    let labels = page.names("label");
    assert!(
        labels.iter().any(|label| label.starts_with(note)),
        "{}",
        page.dump()
    );

    koemawm.go(&mut painel, &seen, "layouts do teclado");
    let none = "Nenhum escolhido: vale o do sistema, agora ";
    koemawm.until(&mut painel, &seen, "the layout in force", |page| {
        page.names("label").iter().any(|label| label.starts_with(none))
    });
    koemawm.search(&mut painel, &seen, "mouse e touchpad");
    let window_mode =
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.";
    let page = koemawm.until(&mut painel, &seen, "the window mode's why", |page| {
        page.says(window_mode)
    });
    assert!(!page.find("switch", "Rolagem natural do mouse").unwrap().sensitive);
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// After an unanswered opening, the recorder records with the window
/// mode's modifier: Alt is `Mod`, as when the first question was answered.
#[test]
fn after_an_unanswered_opening_the_recorder_records_with_the_window_modes_modifier() {
    let (mut koemawm, mut painel, config, seen) = open_unanswered("abertura-gravar", |_| {});
    let file = config.join("koemawm.toml");
    koemawm.go(&mut painel, &seen, "maximizar a janela");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_millis(400));
    koemawm.shows(&mut painel, &seen, "Maximizar a janela", WAITING, None);
    let text = koemawm.press(&mut painel, &[], &[ALT, SHIFT, Q], &file);
    assert_eq!(text, "[shortcuts]\nmaximize_window = \"Mod+Shift+Q\"\n");
    koemawm.shows(
        &mut painel,
        &seen,
        "Maximizar a janela",
        "Alt+Shift+Q",
        Some(true),
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// After an unanswered opening, Deixar sem atalho leaves the action
/// without its window mode's combination.
#[test]
fn after_an_unanswered_opening_an_action_is_left_without_its_combination() {
    let (mut koemawm, mut painel, config, seen) = open_unanswered("abertura-tirar", |_| {});
    let file = config.join("koemawm.toml");
    koemawm.go(&mut painel, &seen, "maximizar a janela");
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\nmaximize_window = \"\"\n");
    koemawm.shows(&mut painel, &seen, "Maximizar a janela", "Nenhum", Some(true));
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// After an unanswered opening, Voltar ao padrão goes back to the window
/// mode's default: Remover a Área de Trabalho's is Alt+Ctrl+W there, which Nova Área de Trabalho
/// has, so the Painel asks first (the real session's, Super+Ctrl+F4, is nobody's).
#[test]
fn after_an_unanswered_opening_an_action_goes_back_to_the_window_modes_default() {
    let mine = "[shortcuts]\nnew_workspace = \"Mod+Ctrl+W\"\nremove_workspace = \"\"\n";
    let (mut koemawm, mut painel, config, seen) = open_unanswered("abertura-padrao", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/koemawm.toml"), mine).unwrap();
    });
    let file = config.join("koemawm.toml");
    koemawm.go(&mut painel, &seen, "remover a area de trabalho");
    for chord in [&[SHIFT, TAB][..], &[SPACE]] {
        koemawm.chord(&mut painel, chord);
        koemawm.wait(&mut painel, Duration::from_millis(400));
    }
    let question = "A combinação Alt+Ctrl+W já é de: Nova Área de Trabalho.";
    koemawm.until(&mut painel, &seen, "the question", |page| page.says(question));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine, "not before Trocar");
    // on to Trocar
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, "[shortcuts]\nnew_workspace = \"\"\n");
    koemawm.shows(
        &mut painel,
        &seen,
        "Remover a Área de Trabalho",
        "Alt+Ctrl+W",
        Some(false),
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// A bar added from the keyboard has the default Ilha's Widgets, in the
/// file and on the page; "Tirar a barra" asks first, naming the bar: Cancelar leaves the bar and
/// the file as they were, and the answer yes takes it out.
#[test]
fn the_ilha_page_adds_a_bar_with_the_default_widgets_and_asks_before_taking_one_out() {
    let (mut koemawm, mut painel, config, seen) = open_seen("ilha-perguntar", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    koemawm.go(&mut painel, &seen, "ilha");
    koemawm.until(&mut painel, &seen, "the Ilha page", |page| {
        page.find("group", "Barra “desk”").is_some()
    });
    koemawm.tab_to(&mut painel, &seen, "text box", "Nome da nova barra");
    koemawm.type_text(&mut painel, "extra");
    let text = koemawm.press(&mut painel, &[], &[ENTER], &file);
    let new_bar = "\n[[bar]]\nname = \"extra\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\"]\n\
                   right = [\"media\", \"volume\", \"keyboard_layout\"]\n";
    assert_eq!(text, format!("{ILHA}{new_bar}"));
    let page = koemawm.until(&mut painel, &seen, "the new bar", |page| {
        page.find("group", "Barra “extra”").is_some()
    });
    // the last bar's rows, in the order of its Zonas
    let rows = page.names("list item");
    assert_eq!(
        rows[rows.len() - 5..],
        [
            "Áreas de Trabalho",
            "Título da janela ativa",
            "Mídia",
            "Volume",
            "Layout do teclado"
        ]
    );
    assert_eq!(
        preview(&page),
        [
            "workspaces",
            "clock",
            "volume",
            "workspaces",
            "title",
            "media",
            "volume",
            "keyboard"
        ]
    );

    // asked first, naming the bar, with the keyboard on Cancelar
    let question = "Tirar a barra “extra”?";
    let asked = |koemawm: &mut Koemawm, painel: &mut Painel| {
        let page = koemawm.read(painel, &seen);
        let remove = page
            .all("button")
            .into_iter()
            .filter(|b| b.name == "Tirar a barra")
            .nth(1);
        seen.click(remove.unwrap());
        koemawm.until(painel, &seen, "the question", |page| {
            page.says(question) && page.find("button", "Cancelar").is_some_and(|b| b.focused)
        });
    };
    asked(&mut koemawm, &mut painel);
    koemawm.type_key(&mut painel, SPACE);
    let page = koemawm.until(&mut painel, &seen, "the question gone", |page| {
        !page.says(question)
    });
    assert!(page.find("group", "Barra “extra”").is_some());
    koemawm.wait(&mut painel, Duration::from_millis(500));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        text,
        "no is nothing written"
    );

    // yes: the bar goes
    asked(&mut koemawm, &mut painel);
    let text = koemawm.press(&mut painel, &[&[TAB]], &[SPACE], &file);
    assert_eq!(text, ILHA);
    koemawm.until(&mut painel, &seen, "the bar taken out", |page| {
        page.find("group", "Barra “extra”").is_none() && page.find("group", "Barra “desk”").is_some()
    });
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The title's letters make a Widget of the Painel's own, which goes out of
/// the file once taken out of its Zona; one written by hand stays.
#[test]
fn the_ilha_page_takes_out_of_the_file_a_widget_it_made_once_no_zona_cites_it() {
    let written = "[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"]\nright = [\"short\"]\n\n\
                   [widget.short]\ntype = \"window_title\"\nmax_length = 30\n";
    let (mut koemawm, mut painel, config, seen) = open_seen("ilha-feito", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), written).unwrap();
    });
    let file = config.join("island.toml");
    koemawm.go(&mut painel, &seen, "ilha");
    koemawm.until(&mut painel, &seen, "the Ilha page", |page| {
        page.find("group", "Barra “desk”").is_some()
    });
    // the centre's title, the first
    koemawm.tab_to(&mut painel, &seen, "spin button", "Letras do título");
    let text = koemawm.press(&mut painel, &[], &[UP], &file);
    let made = format!("{}\n[widget.window_title_1]\n", koema_config::island::MADE);
    assert!(text.contains(&made), "{text}");
    assert!(text.contains("center = [\"window_title_1\"]"), "{text}");

    let gone = "Tirar da zona: Título da janela ativa (window_title_1)";
    koemawm.tab_to(&mut painel, &seen, "button", gone);
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert_eq!(text, written.replace("center = [\"window_title\"]\n", ""));
    koemawm.until(&mut painel, &seen, "the title taken out", |page| {
        page.find("button", gone).is_none()
    });

    // written by hand: it stays
    koemawm.tab_to(
        &mut painel,
        &seen,
        "button",
        "Tirar da zona: Título da janela ativa (short)",
    );
    let text = koemawm.press(&mut painel, &[], &[SPACE], &file);
    assert!(!text.contains("right"), "{text}");
    assert!(
        text.contains("[widget.short]\ntype = \"window_title\"\nmax_length = 30\n"),
        "{text}"
    );
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Under a Tema that does not style the Ilha, the preview draws it with the
/// shell's reserve style, whose 40 px the title stands in.
#[test]
fn the_ilha_preview_has_the_reserve_style_under_a_tema_that_does_not_style_it() {
    let (mut koemawm, mut painel, _, seen) = open_seen("ilha-reserva", |runtime_dir| {
        let config = runtime_dir.join("config/koema");
        std::fs::create_dir_all(config.join("themes")).unwrap();
        std::fs::write(config.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n").unwrap();
        std::fs::write(config.join("shell.toml"), "theme = \"mine.css\"\n").unwrap();
        let text = "[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"]\n";
        std::fs::write(config.join("island.toml"), text).unwrap();
    });
    koemawm.go(&mut painel, &seen, "ilha");
    let page = koemawm.until(&mut painel, &seen, "the preview's title", |page| {
        preview(page) == ["title"]
    });
    let title = (page.all("label").into_iter())
        .find(|label| label.name.starts_with("Relatório"))
        .unwrap();
    let (top, bottom) = seen.top_and_bottom(title);
    assert!(bottom - top >= 40, "{top} to {bottom}");
    assert_eq!(painel.ended, None);
}

/// The Ilha page asks a koemaWM that did not answer again by the shared
/// "ask again", keeping meanwhile the monitors it gave, as before.
#[test]
fn the_ilha_page_asks_again_a_koemawm_that_did_not_answer_and_keeps_its_monitors() {
    let (mut koemawm, mut painel, config, seen) = open_seen("ilha-de-novo", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    let outside = "Fora do koemaWM o Painel de Configurações não sabe quais monitores há: os \
                   monitores de uma barra se escolhem dentro dele.";
    let monitor = |page: &seen::Screen| {
        page.find("checkbox", "Koema Headless")
            .is_some_and(|m| m.sensitive)
    };
    koemawm.go(&mut painel, &seen, "ilha");
    koemawm.until(&mut painel, &seen, "koemaWM's monitor", monitor);
    koemawm.unanswered(&mut painel, &file, &ILHA.replace("desk", "office"));
    koemawm.until(
        &mut painel,
        &seen,
        "the bar of the file, with the monitor",
        |page| {
            assert!(!page.says(outside), "{}", page.dump());
            page.find("group", "Barra “office”").is_some() && monitor(page)
        },
    );
    assert_eq!(painel.ended, None);
}

impl Koemawm {
    /// Where the point `(x, y)` of the Painel's window is on the monitor.
    fn on_screen(&self, (x, y): (i32, i32)) -> (f64, f64) {
        let window = self.state.space.elements().next().expect("the Painel's window");
        let at = self.state.space.element_location(window).unwrap();
        let top = at.y + window.title_bar_height();
        (f64::from(at.x + x), f64::from(top + y))
    }

    /// Where on the monitor a point of the node `role` `name` of the Ilha page is: a quarter in
    /// from its left edge, at `share` of its height.
    fn point(&self, seen: &Seen, page: &seen::Screen, role: &str, name: &str, share: f64) -> (f64, f64) {
        let (_, _, window_width, window_height) = seen.extents(page.all("window")[0]);
        // shortcut: the tree's places leave out the page's and the card's paddings and borders,
        // the same on each side, so a row as wide as the card is that far from the window's right
        // edge; upgrade when GTK places them right or the page's insets differ by side
        let (x, _, width, _) = (page.all("list item").into_iter())
            .map(|row| seen.extents(row))
            .max_by_key(|&(_, _, width, _)| width)
            .expect("a Widget's row");
        let inset = (window_width - x - width) / 2;
        let node = (page.find(role, name)).unwrap_or_else(|| panic!("{name}:\n{}", page.dump()));
        let (x, y, width, height) = seen.extents(node);
        let y = inset + y + (f64::from(height) * share) as i32;
        assert!(
            y > 0 && y < window_height,
            "{name} at {y}, in a window of {window_height}"
        );
        self.on_screen((inset + x + width / 4, y))
    }

    /// Presses the left button at `from` and moves it to `to` in steps, past GTK's 8 px before a
    /// drag starts, the Painel given turns after each: a drag, still held.
    fn drag_to(&mut self, painel: &mut Painel, from: (f64, f64), to: (f64, f64)) {
        let time = self.time();
        self.state.pointer_motion(from.into(), time);
        self.wait(painel, Duration::from_millis(50));
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.wait(painel, Duration::from_millis(50));
        for step in 1..=20 {
            let t = f64::from(step) / 20.0;
            let time = self.time();
            let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.state.pointer_motion(at.into(), time);
            self.wait(painel, Duration::from_millis(20));
        }
        self.wait(painel, Duration::from_millis(200));
    }

    /// Lets go of the left button, and gives `file` once it is no longer `before`, or after a
    /// while.
    fn release(&mut self, painel: &mut Painel, file: &Path, before: &str) -> String {
        let time = self.time();
        self.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
        let until = Instant::now() + Duration::from_secs(3);
        while std::fs::read_to_string(file).unwrap_or_default() == before && Instant::now() < until {
            self.wait(painel, Duration::from_millis(50));
        }
        self.wait(painel, Duration::from_millis(500));
        std::fs::read_to_string(file).unwrap_or_default()
    }

    /// [`Koemawm::drag_to`], then [`Koemawm::release`].
    fn drag(&mut self, painel: &mut Painel, from: (f64, f64), to: (f64, f64), file: &Path) -> String {
        let before = std::fs::read_to_string(file).unwrap_or_default();
        self.drag_to(painel, from, to);
        self.release(painel, file, &before)
    }
}

/// A Widget dragged with the pointer to an empty Zona goes into it, one
/// dropped on the upper half of another Zona's row goes before it, one on the lower half of a row
/// of its own Zona after it, and one let go outside any list stays; each drop is written as the
/// buttons write it, keeping the file's comments.
#[test]
fn the_ilha_page_moves_a_widget_dragged_to_another_zona() {
    let (mut koemawm, mut painel, config, seen) = open_seen("ilha-arrastar", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA).unwrap();
    });
    let file = config.join("island.toml");
    koemawm.go(&mut painel, &seen, "ilha");
    let page = koemawm.until(&mut painel, &seen, "the Ilha page", |page| {
        page.find("group", "Barra “desk”").is_some()
    });
    let point = |koemawm: &Koemawm, page: &seen::Screen, role: &str, name: &str, share: f64| {
        koemawm.point(&seen, page, role, name, share)
    };
    let rows = |page: &seen::Screen, zone: &str| -> Vec<String> {
        let list = page.inside("list", zone);
        list.names("list item").into_iter().map(str::to_owned).collect()
    };

    // the clock into the empty Centro
    let from = point(&koemawm, &page, "list item", "Relógio", 0.5);
    let to = point(&koemawm, &page, "label", "Nenhum Widget nesta zona.", 0.5);
    let text = koemawm.drag(&mut painel, from, to, &file);
    assert!(
        text.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"desk\"\n"),
        "{text}"
    );
    assert!(text.contains("] # first\n"), "{text}");
    assert_eq!(
        zonas(&config),
        [[
            strings(&["workspaces"]),
            strings(&["clock"]),
            strings(&["volume"])
        ]]
    );

    // the workspaces onto the upper half of the clock: before it
    let page = koemawm.until(&mut painel, &seen, "the clock in the Centro", |page| {
        rows(page, "Centro") == ["Relógio"]
    });
    let from = point(&koemawm, &page, "list item", "Áreas de Trabalho", 0.5);
    let to = point(&koemawm, &page, "list item", "Relógio", 0.25);
    koemawm.drag(&mut painel, from, to, &file);
    assert_eq!(
        zonas(&config),
        [[vec![], strings(&["workspaces", "clock"]), strings(&["volume"])]]
    );

    // in its own Zona, onto the lower half of the row below it: after it
    let page = koemawm.until(&mut painel, &seen, "the workspaces in the Centro", |page| {
        rows(page, "Centro") == ["Áreas de Trabalho", "Relógio"]
    });
    let from = point(&koemawm, &page, "list item", "Áreas de Trabalho", 0.5);
    let to = point(&koemawm, &page, "list item", "Relógio", 0.75);
    koemawm.drag(&mut painel, from, to, &file);
    assert_eq!(
        zonas(&config),
        [[vec![], strings(&["clock", "workspaces"]), strings(&["volume"])]]
    );

    // let go outside any list, on the bar's heading: nothing written
    let page = koemawm.until(&mut painel, &seen, "the workspaces after the clock", |page| {
        rows(page, "Centro") == ["Relógio", "Áreas de Trabalho"]
    });
    let before = std::fs::read_to_string(&file).unwrap();
    let from = point(&koemawm, &page, "list item", "Relógio", 0.5);
    let to = point(&koemawm, &page, "label", "Barra “desk”", 0.5);
    assert_eq!(koemawm.drag(&mut painel, from, to, &file), before);
    let page = koemawm.read(&mut painel, &seen);
    assert_eq!(rows(&page, "Centro"), ["Relógio", "Áreas de Trabalho"]);
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// A bar "inteira" with a Widget in each Zona.
const ILHA_INTEIRA: &str = "[[bar]]\nname = \"desk\"\nwidth = \"full\"\nleft = [\"workspaces\"]\n\
                            center = [\"clock\"]\nright = [\"volume\", \"keyboard_layout\"]\n";

/// A bar of a long name with eight Widgets in its Centro, four of them of long names of their own.
const ILHA_MUITOS: &str = "[[bar]]\nname = \"barra do escritório com um nome bem comprido para ver onde \
                           ele corta\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\", \"media\", \
                           \"volume\", \"clock\", \"titulo_do_relatorio_trimestral_de_vendas\", \
                           \"relogio_do_escritorio_de_sao_paulo\", \"midia_da_sala_de_estar\", \
                           \"volume_dos_alto_falantes_da_sala\"]\nright = [\"keyboard_layout\"]\n\n\
                           [widget.titulo_do_relatorio_trimestral_de_vendas]\ntype = \"window_title\"\n\
                           max_length = 80\n\n[widget.relogio_do_escritorio_de_sao_paulo]\ntype = \"clock\"\n\n\
                           [widget.midia_da_sala_de_estar]\ntype = \"media\"\n\n\
                           [widget.volume_dos_alto_falantes_da_sala]\ntype = \"volume\"\n";

/// Not compared: pictures of the Temas page and its bar preview, in the Painel's dark and light
/// looks, for the built-in Temas' translucent background over the preview's stage. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_temas_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-temas", |_| {});
    koemawm.go(&mut painel, &seen, "temas");
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let output = koemawm.outputs[0].clone();
    camera.take(&mut koemawm.state, &output, "painel-temas-escuro");
    std::fs::write(config.join("appearance.toml"), "color_scheme = \"light\"\n").unwrap();
    koemawm.wait(&mut painel, Duration::from_secs(2));
    camera.take(&mut koemawm.state, &output, "painel-temas-claro");
}

/// Not compared: pictures of the Ilha page, with the default Ilha, in the Painel's dark and light
/// looks, and its preview under a Tema that does not style the Ilha (the fallback colours); a bar
/// "inteira" and a bar of long names with eight Widgets in a Zona, each in the Painel's own window
/// and maximised on a monitor 700 px wide, with the menu of "Acrescentar um Widget"; each window's
/// width printed, for a person to look at. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_ilha_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let default = ["workspaces", "title", "media", "volume", "keyboard"];
    let mut picture = |koemawm: &mut Koemawm, painel: &mut Painel, name: &str| {
        koemawm.wait(painel, Duration::from_secs(1));
        let output = koemawm.outputs[0].clone();
        camera.take(&mut koemawm.state, &output, name);
        // a window grown past what it was given shows here, not always in the picture
        let window = koemawm.state.space.elements().next().unwrap().geometry();
        eprintln!("{name}: the window {}x{}", window.size.w, window.size.h);
    };
    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-ilha", |_| {});
    koemawm.go(&mut painel, &seen, "ilha");
    koemawm.until(&mut painel, &seen, "the default Ilha's preview", |page| {
        preview(page) == default
    });
    // the page is taller than the window: the wheel over it, down (positive) or up
    let scroll = |koemawm: &mut Koemawm, painel: &mut Painel, steps: i32| {
        use smithay::{
            backend::input::{Axis, AxisSource},
            input::pointer::AxisFrame,
        };
        // on the page, right of the sidebar, in a window of any width
        let at = koemawm.on_screen((450, 400));
        for _ in 0..20 {
            let time = koemawm.time();
            koemawm.state.pointer_motion(at.into(), time);
            let frame = (AxisFrame::new(time).source(AxisSource::Wheel))
                .value(Axis::Vertical, f64::from(steps) * 15.0)
                .v120(Axis::Vertical, steps * 120);
            koemawm.state.pointer_axis(frame);
            koemawm.wait(painel, Duration::from_millis(30));
        }
    };
    picture(&mut koemawm, &mut painel, "painel-ilha-escuro");
    scroll(&mut koemawm, &mut painel, 1);
    picture(&mut koemawm, &mut painel, "painel-ilha-escuro-fim");
    std::fs::write(config.join("appearance.toml"), "color_scheme = \"light\"\n").unwrap();
    koemawm.wait(&mut painel, Duration::from_secs(2));
    picture(&mut koemawm, &mut painel, "painel-ilha-claro-fim");
    scroll(&mut koemawm, &mut painel, -1);
    picture(&mut koemawm, &mut painel, "painel-ilha-claro");
    drop(painel);

    let (mut koemawm, mut painel, _, seen) = open_seen("fotos-ilha-reserva", |runtime_dir| {
        let config = runtime_dir.join("config/koema");
        std::fs::create_dir_all(config.join("themes")).unwrap();
        std::fs::write(config.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n").unwrap();
        std::fs::write(config.join("shell.toml"), "theme = \"mine.css\"\n").unwrap();
    });
    koemawm.go(&mut painel, &seen, "ilha");
    let page = koemawm.until(&mut painel, &seen, "the preview", |page| preview(page) == default);
    picture(&mut koemawm, &mut painel, "painel-ilha-tema-sem-ilha");

    // a Widget dragged over another Zona's list, held
    let from = koemawm.point(&seen, &page, "list item", "Áreas de Trabalho", 0.5);
    let to = koemawm.point(&seen, &page, "list item", "Título da janela ativa", 0.75);
    koemawm.drag_to(&mut painel, from, to);
    picture(&mut koemawm, &mut painel, "painel-ilha-arrastando");
    drop(painel);

    // the menu of "Acrescentar um Widget", opened from the keyboard, which brings its button
    // into view
    let open_menu = |koemawm: &mut Koemawm, painel: &mut Painel, seen: &Seen, zona: &str| {
        let button = format!("Acrescentar um Widget: {zona}");
        koemawm.tab_to(painel, seen, "toggle button", &button);
        koemawm.type_key(painel, SPACE);
        // a name only the menu has
        koemawm.until(painel, seen, "the menu", |page| {
            page.find("button", "Título da janela ativa").is_some()
        });
    };
    let narrow = Koemawm::narrow;
    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-ilha-inteira", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_INTEIRA).unwrap();
    });
    assert_eq!(zonas(&config).len(), 1, "the file read without an error");
    koemawm.go(&mut painel, &seen, "ilha");
    koemawm.until(&mut painel, &seen, "the preview", |page| {
        preview(page) == ["workspaces", "clock", "volume", "keyboard"]
    });
    picture(&mut koemawm, &mut painel, "painel-ilha-inteira");
    open_menu(&mut koemawm, &mut painel, &seen, "Direita");
    picture(&mut koemawm, &mut painel, "painel-ilha-menu");
    koemawm.type_key(&mut painel, ESC);
    narrow(&mut koemawm, &mut painel);
    picture(&mut koemawm, &mut painel, "painel-ilha-inteira-estreita");
    drop(painel);

    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-ilha-muitos", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_MUITOS).unwrap();
    });
    assert_eq!(zonas(&config)[0][1].len(), 8, "the file read without an error");
    koemawm.go(&mut painel, &seen, "ilha");
    koemawm.until(&mut painel, &seen, "the eight rows of the Centro", |page| {
        page.inside("list", "Centro").all("list item").len() == 8
    });
    picture(&mut koemawm, &mut painel, "painel-ilha-muitos");
    scroll(&mut koemawm, &mut painel, 1);
    picture(&mut koemawm, &mut painel, "painel-ilha-muitos-fim");
    scroll(&mut koemawm, &mut painel, -1);

    narrow(&mut koemawm, &mut painel);
    picture(&mut koemawm, &mut painel, "painel-ilha-estreita");
    scroll(&mut koemawm, &mut painel, 1);
    picture(&mut koemawm, &mut painel, "painel-ilha-estreita-fim");
    open_menu(&mut koemawm, &mut painel, &seen, "Esquerda");
    picture(&mut koemawm, &mut painel, "painel-ilha-estreita-menu");
}

/// Not compared: pictures of the Efeitos de Fundo and Animações pages in the Painel's
/// dark and light looks, in its own window and maximised on a monitor 700 px wide, with the
/// sidebar of icons only; Efeitos de Fundo under Automático with the level koemaWM chose. Run
/// with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_efeitos_and_animacoes_pages() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let mut picture = |koemawm: &mut Koemawm, painel: &mut Painel, name: &str| {
        koemawm.wait(painel, Duration::from_secs(1));
        let output = koemawm.outputs[0].clone();
        camera.take(&mut koemawm.state, &output, name);
    };
    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-efeitos", |_| {});
    koemawm.state.renderer = Some("llvmpipe (LLVM 21.1.8, 256 bits)".to_owned());
    koemawm.state.quality = koema_config::koemawm::Level::Low;
    // both pages, the dark look then the light, as wide and as narrow
    let pages = |koemawm: &mut Koemawm,
                 painel: &mut Painel,
                 picture: &mut dyn FnMut(&mut Koemawm, &mut Painel, &str),
                 width: &str| {
        for (scheme, file) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), file).unwrap();
            koemawm.go(painel, &seen, "qualidade dos efeitos");
            koemawm.until(painel, &seen, "the level koemaWM chose", |page| {
                ends_with(page, "pelo programa llvmpipe (LLVM 21.1.8, 256 bits).")
            });
            picture(koemawm, painel, &format!("painel-efeitos-{scheme}-{width}"));
            koemawm.go(painel, &seen, "animacoes ligadas");
            picture(koemawm, painel, &format!("painel-animacoes-{scheme}-{width}"));
        }
    };
    pages(&mut koemawm, &mut painel, &mut picture, "larga");
    koemawm.narrow(&mut painel);
    pages(&mut koemawm, &mut painel, &mut picture, "estreita");
}

/// Not compared: pictures of the Barra de Tarefas page in the
/// Painel's dark and light looks, in its own window and maximised on a monitor 700 px wide, with
/// the alternador, the alignment and the size, and the sample bar at its largest. Run with the
/// folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_barra_de_tarefas_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-barra", |_| {});
    save(&config.join("shell.toml"), "taskbar_size = \"large\"\n");
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.go(&mut painel, &seen, "alinhamento");
            koemawm.wait(&mut painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            let name = format!("painel-barra-{scheme}-{width}");
            camera.take(&mut koemawm.state, &output, &name);
        }
    }
}

/// Not compared: pictures of the Tiling page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide, with the defaults and with
/// the room and the border at their widest; and its rules with the window that edits one
///. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_tiling_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen) = open_seen("fotos-tiling", |_| {});
    let widest = "[tiling]\ngap = 100\nmargin = 100\nborder_width = 16\n";
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            for (room, file) in [("padrao", ""), ("maximo", widest)] {
                save(&config.join("koemawm.toml"), file);
                koemawm.go(&mut painel, &seen, "layout padrao");
                koemawm.wait(&mut painel, Duration::from_secs(1));
                let output = koemawm.outputs[0].clone();
                let name = format!("painel-tiling-{scheme}-{width}-{room}");
                camera.take(&mut koemawm.state, &output, &name);
            }
        }
    }
    // the rules, one of them wrong, and the window that edits one, in the narrow window
    let rules = "[[tiling.rules]]\napp_id = \"org.gnome.Calculator\"\naction = \"float\"\n\
                 [[tiling.rules]]\napp_id = { starts_with = \"org.kde\" }\ntitle = { regex = \"(\" }\n\
                 action = \"ignore\"\nworkspace = 2\n";
    save(&config.join("koemawm.toml"), rules);
    koemawm.go(&mut painel, &seen, "regras por aplicativo");
    koemawm.wait(&mut painel, Duration::from_secs(1));
    let output = koemawm.outputs[0].clone();
    camera.take(&mut koemawm.state, &output, "painel-tiling-regras");
    // the keyboard is on the first rule's Mover para baixo: its Editar is the next
    koemawm.chord(&mut painel, &[TAB]);
    koemawm.wait(&mut painel, Duration::from_millis(300));
    koemawm.type_key(&mut painel, SPACE);
    koemawm.wait(&mut painel, Duration::from_secs(1));
    camera.take(&mut koemawm.state, &output, "painel-tiling-regra-janela");
}

/// A fake NetworkManager on the Painel's system bus, both gone with the test.
struct FakeNetwork {
    nm: private_nm::Nm,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and a fake
/// NetworkManager on it (see `Nm::start` for the arguments), before the Painel starts.
fn open_network(
    name: &str,
    wifi: Option<bool>,
    wired: bool,
    aps: Vec<private_objects::Interfaces>,
    saved: &[(&[u8], bool)],
) -> (Koemawm, Painel, PathBuf, Seen, FakeNetwork) {
    let mut fake = None;
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let nm = private_nm::Nm::start(&bus.address, wifi, wired, aps, saved);
        fake = Some(FakeNetwork { nm, _bus: bus });
    });
    (koemawm, painel, config, seen, fake.unwrap())
}

impl Koemawm {
    /// The Rede page, chosen by the search, once it shows the Wi-Fi's switch.
    fn rede(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "rede");
        self.until(painel, seen, "the Rede page", |page| {
            page.find("switch", "Wi-Fi").is_some()
        })
    }
}

/// What the Painel's log has: its standard error, which a test sets aside.
fn log_of(config: &Path) -> String {
    let log = config.parent().unwrap().parent().unwrap().join("painel.log");
    std::fs::read_to_string(log).unwrap_or_default()
}

/// The Painel the tests start is on the system bus of its test and nowhere
/// else, so no test reaches the NetworkManager of the machine that runs it; without a bus
/// started, the Rede page says the service is absent, dims its two cards and the switch.
#[test]
fn the_painel_started_by_the_tests_is_not_on_the_machines_system_bus() {
    let (mut koemawm, mut painel, config, seen) = open_seen("rede-sem-barramento", |_| {});
    let environ = std::fs::read(format!("/proc/{}/environ", painel.child.id())).unwrap();
    let runtime_dir = config.parent().unwrap().parent().unwrap();
    let address = (environ.split(|&b| b == 0))
        .find_map(|var| var.strip_prefix(b"DBUS_SYSTEM_BUS_ADDRESS="))
        .map(|value| String::from_utf8_lossy(value).into_owned());
    assert_eq!(address, Some(seen::private_bus::system_address(runtime_dir)));
    assert!(
        runtime_dir.join("system-bus").symlink_metadata().is_err(),
        "nobody listens there"
    );

    let absent = "O serviço de rede não está rodando";
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the service absent, said twice", |page| {
        page.all("label")
            .iter()
            .filter(|label| label.name == absent)
            .count()
            == 2
    });
    assert!(
        !page.find("switch", "Wi-Fi").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// The Rede page against a fake NetworkManager: the networks show once each,
/// as plain text, with the signal and the lock; a click connects and a click on the one in use
/// leaves it; a failure is shown; what would ask an administrator's password is dimmed and says
/// why; the switch switches; NetworkManager leaving and coming back is followed, and the cable
/// with it.
#[test]
fn the_rede_page_follows_networkmanager_connects_a_network_and_switches_the_wifi() {
    use private_nm::{Connect, ap};
    let mut aps = vec![ap(b"Casa", 70, true), ap(b"<b>Mercado</b>", 60, false)];
    let many: Vec<String> = (0..40).map(|n| format!("Rede {n:02}")).collect();
    aps.extend(many.iter().map(|name| ap(name.as_bytes(), 35, true)));
    let (mut koemawm, mut painel, _, seen, fake) =
        open_network("rede", Some(true), false, aps, &[(b"Casa", true)]);
    let nm = &fake.nm;
    let calls = |method: &str| {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(&format!(" {method}")))
            .count()
    };
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the networks, free to click", |page| {
        page.find("button", "Casa").is_some_and(|casa| casa.sensitive)
            && page.find("button", "Rede 39").is_some()
            && page.says("Desconectado")
            && page.says("Sem conexão")
    });
    assert!(page.says("Sistema"), "the group of the page");
    let switch = |page: &seen::Screen| page.find("switch", "Wi-Fi").cloned().expect("the switch");
    assert!(switch(&page).chosen && switch(&page).sensitive, "{}", page.dump());
    assert_eq!(
        seen.description(page.find("button", "Casa").unwrap()),
        "com senha"
    );
    // a name is bytes from the air: text, never markup
    let mercado = page
        .find("button", "<b>Mercado</b>")
        .expect("the network, by its name as text");
    assert_eq!(seen.description(mercado), "");
    koemawm.until(&mut painel, &seen, "one search asked", |_| {
        calls("RequestScan") == 1
    });

    // a click connects: connecting for a while, then connected
    nm.script.lock().unwrap().connect = Connect::Waits;
    seen.click(page.find("button", "Casa").unwrap());
    koemawm.until(&mut painel, &seen, "connecting", |page| {
        (page.find("button", "Casa")).is_some_and(|casa| seen.description(casa) == "Conectando…. com senha")
            && page.says("Conectando a Casa…")
    });
    nm.script.lock().unwrap().connect = Connect::Works;
    let page = koemawm.until(&mut painel, &seen, "connected", |page| {
        (page.find("button", "Casa")).is_some_and(|casa| seen.description(casa) == "Conectada. com senha")
            && page.says("Conectado a Casa")
    });
    // a click on the one in use leaves it
    seen.click(page.find("button", "Casa").unwrap());
    let page = koemawm.until(&mut painel, &seen, "left", |page| page.says("Sem conexão"));
    assert_eq!(calls("Disconnect"), 1);
    // one that fails says so
    nm.script.lock().unwrap().connect = Connect::Fails;
    seen.click(page.find("button", "Casa").unwrap());
    koemawm.until(&mut painel, &seen, "the failure", |page| {
        page.says("Não foi possível conectar a Casa")
    });
    nm.script.lock().unwrap().connect = Connect::Works;

    // what would ask an administrator's password is dimmed and says why
    let needs_password = "Esta ação pede a senha de administrador";
    nm.permissions_change(Some("auth"));
    let page = koemawm.until(&mut painel, &seen, "dimmed", |page| {
        !switch(page).sensitive && page.says(needs_password)
    });
    assert_eq!(seen.description(&switch(&page)), needs_password);
    let casa = page.find("button", "Casa").expect("still listed");
    assert!(!casa.sensitive);
    assert_eq!(seen.description(casa), format!("com senha. {needs_password}"));
    nm.permissions_change(Some("yes"));
    let page = koemawm.until(&mut painel, &seen, "free again", |page| {
        switch(page).sensitive && !page.says(needs_password)
    });

    // switched off: NetworkManager is asked, the networks go
    seen.click(&switch(&page));
    koemawm.until(&mut painel, &seen, "off, without the networks", |page| {
        !nm.wifi_enabled() && page.says("Desligado") && page.find("button", "Casa").is_none()
    });
    // and on again with the keyboard, which the search brings to the page's first control
    koemawm.rede(&mut painel, &seen);
    koemawm.focus_on(&mut painel, &seen, "Wi-Fi");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "on again", |page| {
        nm.wifi_enabled() && page.find("button", "Casa").is_some()
    });

    // NetworkManager goes with the page open: dimmed, saying so; and comes back, on a cable
    let absent = "O serviço de rede não está rodando";
    nm.service.quit();
    koemawm.until(&mut painel, &seen, "the service gone", |page| {
        page.all("label")
            .iter()
            .filter(|label| label.name == absent)
            .count()
            == 2
            && !switch(page).sensitive
    });
    let _again = private_nm::Nm::start(&fake._bus.address, None, true, vec![], &[]);
    koemawm.until(&mut painel, &seen, "the service back, on a cable", |page| {
        page.says("Rede cabeada em uso. Nenhum aparelho de Wi-Fi") && page.says("Conectado")
    });
    assert_eq!(painel.ended, None);
}

/// A new network with a password is joined from the page. A click opens the
/// field with the keyboard on it; what cannot be a password is not sent; what is typed is hidden
/// from a screen reader until asked to show; Esc closes the field and leaves the Painel; a wrong
/// password says so and leaves nothing saved; the right one connects, sent as typed. Nothing
/// typed is on the screen reader's tree or in the Painel's log.
#[test]
fn a_new_network_is_joined_from_the_rede_page_and_its_password_is_never_shown() {
    let aps = vec![
        private_nm::ap(b"Nova", 90, true),
        private_nm::ap(b"Mercado", 30, false),
    ];
    let (mut koemawm, mut painel, config, seen, fake) =
        open_network("rede-senha", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    nm.script.lock().unwrap().password = "senhacerta";
    let added = || {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(" AddAndActivateConnection"))
            .count()
    };
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the network, free to click", |page| {
        page.find("button", "Nova").is_some_and(|nova| nova.sensitive)
    });
    let nova = page.find("button", "Nova").unwrap().clone();
    // the entry is named as the line above it
    let entry = |page: &seen::Screen| {
        (page.nodes().iter())
            .find(|node| node.name == "Senha de Nova" && node.role != "label")
            .cloned()
    };
    // nothing the screen reader is told, or the log, says `word`
    let never_said = |koemawm: &mut Koemawm, painel: &mut Painel, word: &str| {
        let page = koemawm.read(painel, &seen);
        assert!(!page.dump().contains(word), "{}", page.dump());
        for node in page.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
        assert!(!log_of(&config).contains(word), "the Painel's log");
    };

    // a click asks the password, with the keyboard on the field, and sends nothing
    seen.click(&nova);
    let page = koemawm.until(&mut painel, &seen, "the field, with the keyboard", |page| {
        entry(page).is_some_and(|entry| entry.focused)
    });
    let field = entry(&page).unwrap();
    assert!(
        !page.find("button", "Conectar").unwrap().sensitive,
        "nothing typed yet"
    );
    assert_eq!(
        seen.description(page.find("button", "Conectar").unwrap()),
        "A senha tem de 8 a 63 caracteres"
    );
    // too short to be a password: Enter sends nothing
    koemawm.type_text(&mut painel, "curta");
    koemawm.until(&mut painel, &seen, "five letters typed, hidden", |_| {
        seen.text(&field).chars().count() == 5
    });
    assert_ne!(seen.text(&field), "curta");
    never_said(&mut koemawm, &mut painel, "curta");
    koemawm.type_key(&mut painel, ENTER);
    // shown when asked
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("toggle button", "Mostrar a senha").expect("the toggle"));
    koemawm.until(&mut painel, &seen, "shown", |_| seen.text(&field) == "curta");
    seen.click(page.find("toggle button", "Mostrar a senha").unwrap());
    koemawm.until(&mut painel, &seen, "hidden again", |_| {
        seen.text(&field) != "curta"
    });
    assert_eq!(added(), 0);

    // Esc: the field goes, the Painel stays, the keyboard back on the network
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(
        &mut painel,
        &seen,
        "the field gone, the keyboard on the network",
        |page| entry(page).is_none() && page.find("button", "Nova").is_some_and(|nova| nova.focused),
    );

    // a wrong password, by Enter: the page says so, nothing stays saved
    seen.click(&nova);
    let page = koemawm.until(&mut painel, &seen, "the field again", |page| {
        entry(page).is_some_and(|entry| entry.focused)
    });
    assert_eq!(
        seen.text(&entry(&page).unwrap()),
        "",
        "what was typed before is gone"
    );
    koemawm.type_text(&mut painel, "senhaerrada");
    koemawm.until(&mut painel, &seen, "typed", |page| {
        page.find("button", "Conectar")
            .is_some_and(|connect| connect.sensitive)
    });
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the password did not serve", |page| {
        page.says("A senha de Nova não serviu") && entry(page).is_none() && nm.saved() == 0
    });
    assert_eq!(added(), 1);
    never_said(&mut koemawm, &mut painel, "senhaerrada");

    // the right one, by Conectar: connected, with exactly what was typed
    let page = koemawm.until(&mut painel, &seen, "free to try again", |page| {
        (page.find("button", "Nova"))
            .is_some_and(|nova| nova.sensitive && seen.description(nova) == "com senha")
    });
    seen.click(page.find("button", "Nova").unwrap());
    koemawm.until(&mut painel, &seen, "the field, empty", |page| {
        entry(page).is_some_and(|entry| entry.focused && seen.text(&entry).is_empty())
    });
    koemawm.type_text(&mut painel, "senhacerta");
    let page = koemawm.until(&mut painel, &seen, "typed", |page| {
        page.find("button", "Conectar")
            .is_some_and(|connect| connect.sensitive)
    });
    never_said(&mut koemawm, &mut painel, "senhacerta");
    seen.click(page.find("button", "Conectar").unwrap());
    koemawm.until(&mut painel, &seen, "connected", |page| {
        (page.find("button", "Nova")).is_some_and(|nova| seen.description(nova) == "Conectada. com senha")
            && entry(page).is_none()
    });
    let sent = nm.added().last().unwrap().print(false).to_string();
    assert!(
        sent.contains("'psk': <'senhacerta'>"),
        "what was typed, and nothing else"
    );
    never_said(&mut koemawm, &mut painel, "senhacerta");
    assert_eq!(painel.ended, None);
}

/// A long name from the air and a field asking a password do not widen the
/// page: in a window as narrow as the monitor the Painel keeps its sidebar of icons and the
/// page still works.
#[test]
fn the_rede_page_works_from_the_keyboard_in_a_narrow_window() {
    // 32 bytes, the most a name has
    let long = "Uma rede com um nome muito longo";
    assert_eq!(long.len(), 32);
    let aps = vec![
        private_nm::ap(long.as_bytes(), 90, true),
        private_nm::ap(b"Casa", 60, true),
    ];
    let (mut koemawm, mut painel, _, seen, _fake) =
        open_network("rede-estreita", Some(true), false, aps, &[(b"Casa", true)]);
    koemawm.rede(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the networks", |page| {
        page.find("button", long).is_some_and(|button| button.sensitive)
    });
    // the field open on the long name, which is the widest the page gets
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", long).unwrap());
    koemawm.until(&mut painel, &seen, "the field", |page| {
        page.find("button", "Conectar").is_some()
    });
    koemawm.narrow(&mut painel);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // the keyboard still goes from the field to the switch and back
    koemawm.type_text(&mut painel, "senhacompleta");
    koemawm.until(&mut painel, &seen, "typed in the narrow window", |page| {
        page.find("button", "Conectar")
            .is_some_and(|connect| connect.sensitive)
    });
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the field gone", |page| {
        page.find("button", "Conectar").is_none() && page.find("button", long).is_some_and(|b| b.focused)
    });
    assert_eq!(painel.ended, None);
}

/// A text box of the page by its name (the label above it has the same).
fn text_box(page: &seen::Screen, name: &str) -> Option<seen::Node> {
    (page.nodes().iter())
        .find(|node| node.name == name && node.role != "label")
        .cloned()
}

/// A saved network is forgotten after a question, from the list of saved
/// networks (whether it is in range or not); Esc and Cancelar forget nothing and give the
/// keyboard back; a connection every user may use asks the system's action, which dims the button
/// and says why without touching the others.
#[test]
fn a_saved_network_is_forgotten_after_a_question_and_each_action_is_dimmed_on_its_own() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let saved: [(&[u8], bool); 2] = [(b"Casa", true), (b"Longe", true)];
    let (mut koemawm, mut painel, _, seen, fake) =
        open_network("rede-esquecer", Some(true), false, aps, &saved);
    let nm = &fake.nm;
    let deletes = || {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(" Delete"))
            .count()
    };
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "both saved, free to forget", |page| {
        ["Esquecer Casa", "Esquecer Longe"]
            .iter()
            .all(|name| page.find("button", name).is_some_and(|button| button.sensitive))
            && page.says("Redes salvas")
    });
    assert!(page.find("button", "Esquecer").is_none(), "no question yet");

    // a question first, the keyboard on the safe answer; Esc forgets nothing
    seen.click(page.find("button", "Esquecer Longe").unwrap());
    koemawm.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says("Esquecer Longe?")
            && page
                .find("button", "Cancelar")
                .is_some_and(|cancel| cancel.focused)
    });
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(
        &mut painel,
        &seen,
        "the question gone, the keyboard back",
        |page| {
            !page.says("Esquecer Longe?") && page.find("button", "Esquecer Longe").is_some_and(|b| b.focused)
        },
    );
    assert_eq!((deletes(), nm.saved()), (0, 2));

    // what only the system's action allows is dimmed alone, saying why
    nm.system_permission_changes(Some("auth"));
    let needs_password = "Esta ação pede a senha de administrador";
    let page = koemawm.until(&mut painel, &seen, "the saved ones dimmed", |page| {
        page.find("button", "Esquecer Longe")
            .is_some_and(|button| !button.sensitive)
    });
    assert_eq!(
        seen.description(page.find("button", "Esquecer Longe").unwrap()),
        needs_password
    );
    assert!(
        page.find("switch", "Wi-Fi").unwrap().sensitive,
        "the rest is free"
    );
    nm.system_permission_changes(None);
    koemawm.until(&mut painel, &seen, "free again", |page| {
        page.find("button", "Esquecer Longe")
            .is_some_and(|button| button.sensitive)
    });

    // Cancelar, then yes: the connection is deleted, and the list follows
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Longe").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question gone", |page| {
        page.find("button", "Esquecer").is_none()
    });
    assert_eq!(deletes(), 0);
    seen.click(page.find("button", "Esquecer Longe").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question again", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Esquecer").unwrap());
    koemawm.until(&mut painel, &seen, "forgotten", |page| {
        page.find("button", "Esquecer Longe").is_none() && page.find("button", "Esquecer").is_none()
    });
    assert_eq!((deletes(), nm.saved()), (1, 1));
    assert!(
        nm.service
            .calls()
            .contains(&"/org/freedesktop/NetworkManager/Settings/2 Delete".to_owned())
    );
    // the one in range stays, listed and saved
    let page = koemawm.read(&mut painel, &seen);
    assert!(page.find("button", "Casa").is_some() && page.find("button", "Esquecer Casa").is_some());
    assert_eq!(painel.ended, None);
}

/// A hidden network is joined from the page by its name and password. Conectar
/// waits for a name and a password of its kind and says the rule; the password is never in the
/// screen reader's tree or the log; a wrong one says so and leaves nothing saved; the right one
/// connects, the name and the password sent as typed, as a hidden network; saving not free dims
/// the button and says why.
#[test]
fn a_hidden_network_is_joined_from_the_rede_page_and_its_password_is_never_shown() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let (mut koemawm, mut painel, config, seen, fake) =
        open_network("rede-oculta", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    nm.script.lock().unwrap().password = "senhacerta";
    koemawm.rede(&mut painel, &seen);
    let opener = "Entrar em uma rede oculta…";
    let page = koemawm.until(&mut painel, &seen, "the button, free", |page| {
        page.find("button", opener).is_some_and(|button| button.sensitive)
    });
    let never_said = |koemawm: &mut Koemawm, painel: &mut Painel, word: &str| {
        let page = koemawm.read(painel, &seen);
        assert!(!page.dump().contains(word), "{}", page.dump());
        for node in page.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
        assert!(!log_of(&config).contains(word), "the Painel's log");
    };

    // the form, the keyboard on the name; nothing can be joined yet
    seen.click(page.find("button", opener).unwrap());
    let page = koemawm.until(&mut painel, &seen, "the form, on the name", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
    });
    let connect = |page: &seen::Screen| page.find("button", "Conectar").cloned().expect("Conectar");
    assert!(!connect(&page).sensitive);
    assert_eq!(seen.description(&connect(&page)), "Digite o nome da rede");
    koemawm.type_text(&mut painel, "oculta");
    let page = koemawm.until(&mut painel, &seen, "the name typed, a password missing", |page| {
        seen.description(&connect(page)) == "A senha tem de 8 a 63 caracteres"
    });
    assert!(!connect(&page).sensitive);

    // a wrong password: the page says so, nothing stays saved, nothing of it is shown
    assert!(text_box(&page, "Senha da rede oculta").is_some());
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha da rede oculta");
    koemawm.type_text(&mut painel, "senhaerrada");
    let page = koemawm.until(&mut painel, &seen, "typed", |page| connect(page).sensitive);
    let field = text_box(&page, "Senha da rede oculta").unwrap();
    assert_ne!(seen.text(&field), "senhaerrada");
    never_said(&mut koemawm, &mut painel, "senhaerrada");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the password did not serve", |page| {
        page.says("A senha de oculta não serviu")
            && page.find("button", "Conectar").is_none()
            && nm.saved() == 0
    });
    never_said(&mut koemawm, &mut painel, "senhaerrada");

    // Esc closes the form and leaves the Painel
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", opener).unwrap());
    let page = koemawm.until(&mut painel, &seen, "the form again, empty", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused && seen.text(&name).is_empty())
    });
    assert!(text_box(&page, "Senha da rede oculta").is_some_and(|field| seen.text(&field).is_empty()));
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(
        &mut painel,
        &seen,
        "the form gone, the keyboard on its button",
        |page| {
            page.find("button", "Conectar").is_none()
                && page.find("button", opener).is_some_and(|b| b.focused)
        },
    );

    // the right one, by the keyboard: the name, then the password, then Conectar
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
    });
    koemawm.type_text(&mut painel, "oculta");
    koemawm.until(&mut painel, &seen, "the name typed", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| seen.text(&name) == "oculta")
    });
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha da rede oculta");
    koemawm.type_text(&mut painel, "senhacerta");
    let page = koemawm.until(&mut painel, &seen, "typed", |page| connect(page).sensitive);
    never_said(&mut koemawm, &mut painel, "senhacerta");
    seen.click(&connect(&page));
    koemawm.until(&mut painel, &seen, "connected", |page| {
        (page.find("button", "oculta"))
            .is_some_and(|oculta| seen.description(oculta) == "Conectada. com senha")
            && page.find("button", "Conectar").is_none()
            && page.says("Conectado a oculta")
    });
    let sent = nm.added().last().unwrap().print(false).to_string();
    for part in [
        "'hidden': <true>",
        "'psk': <'senhacerta'>",
        "'key-mgmt': <'wpa-psk'>",
    ] {
        assert!(sent.contains(part), "{part} in {sent}");
    }
    never_said(&mut koemawm, &mut painel, "senhacerta");

    // saving is not free: the button is dimmed and says why
    nm.permissions_change(Some("auth"));
    let page = koemawm.until(&mut painel, &seen, "dimmed", |page| {
        page.find("button", opener)
            .is_some_and(|button| !button.sensitive)
    });
    assert_eq!(
        seen.description(page.find("button", opener).unwrap()),
        "Esta ação pede a senha de administrador"
    );
    assert_eq!(painel.ended, None);
}

/// The cable is read from its device: connected, plugged in without a
/// connection, unplugged, and no cable device at all (the card is not there); the details of the
/// cable and of the Wi-Fi in use, read only, come as the service has them and go with the
/// connection; an IPv4 address, a router, servers of both kinds.
#[test]
fn the_cable_and_the_details_of_the_connection_in_use_come_from_the_devices() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let (mut koemawm, mut painel, _, seen, fake) =
        open_network("rede-detalhes", Some(true), true, aps, &[(b"Casa", true)]);
    let nm = &fake.nm;
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the cable up, no details", |page| {
        page.says("Conectado") && page.says("Cabo")
    });
    assert!(
        !page.says("Detalhes") && !page.says("Roteador"),
        "{}",
        page.dump()
    );

    nm.give_ipv4(private_nm::WIRED, "192.168.0.5", 24, "192.168.0.1", &["1.1.1.1"]);
    let page = koemawm.until(&mut painel, &seen, "the cable's addresses", |page| {
        page.says("192.168.0.5/24") && page.says("192.168.0.1") && page.says("1.1.1.1")
    });
    assert!(page.says("Endereço IPv4") && page.says("Roteador") && page.says("DNS"));
    assert!(!page.says("Endereço IPv6"), "none yet");
    let dns = "2001:4860:4860::8888"
        .parse::<std::net::Ipv6Addr>()
        .unwrap()
        .octets();
    nm.give_ipv6(private_nm::WIRED, "fd00::5", 64, "fd00::1", &[dns]);
    koemawm.until(&mut painel, &seen, "the IPv6 ones", |page| {
        page.says("Endereço IPv6")
            && page.says("fd00::5/64")
            && page.says("192.168.0.1, fd00::1")
            && page.says("1.1.1.1, 2001:4860:4860::8888")
    });

    // the Wi-Fi's own, once a network is in use
    let page = koemawm.until(&mut painel, &seen, "the network, free to click", |page| {
        page.find("button", "Casa").is_some_and(|casa| casa.sensitive)
    });
    nm.give_ipv4(private_nm::WIFI, "10.0.0.7", 8, "10.0.0.1", &["10.0.0.1"]);
    seen.click(page.find("button", "Casa").unwrap());
    koemawm.until(&mut painel, &seen, "connected, with its details", |page| {
        page.says("Conectado a Casa") && page.says("10.0.0.7/8")
    });
    // and gone with the connection
    seen.click(koemawm.read(&mut painel, &seen).find("button", "Casa").unwrap());
    koemawm.until(&mut painel, &seen, "left, without them", |page| {
        page.says("Rede cabeada em uso") && !page.says("10.0.0.7/8")
    });

    // the cable's states
    nm.plug(true, false);
    let page = koemawm.until(&mut painel, &seen, "plugged in, without a connection", |page| {
        page.says("Cabo ligado, sem conexão")
    });
    assert!(!page.says("192.168.0.5/24"));
    nm.plug(false, false);
    koemawm.until(&mut painel, &seen, "unplugged", |page| page.says("Desconectado"));
    nm.remove_cable();
    let page = koemawm.until(&mut painel, &seen, "no cable's device, no card", |page| {
        !page.says("Cabo")
    });
    assert!(!page.says("Desconectado"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// The longest of what the new parts show does not widen the page: in a
/// window as narrow as the monitor the details cut their values, and the hidden network's form
/// and the question before forgetting still work from the keyboard.
#[test]
fn the_details_the_hidden_form_and_the_question_fit_a_narrow_window() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let long = "uma rede com um nome muito longo";
    let saved: [(&[u8], bool); 1] = [(long.as_bytes(), true)];
    let (mut koemawm, mut painel, _, seen, fake) =
        open_network("rede-estreita-2", Some(true), true, aps, &saved);
    let nm = &fake.nm;
    let dns: Vec<[u8; 16]> = (1..=3u16)
        .map(|n| {
            format!("2001:0db8:85a3:0000:0000:8a2e:0370:{n:04x}")
                .parse::<std::net::Ipv6Addr>()
                .unwrap()
                .octets()
        })
        .collect();
    nm.give_ipv4(
        private_nm::WIRED,
        "192.168.100.200",
        24,
        "192.168.100.1",
        &["192.168.100.1", "8.8.8.8", "8.8.4.4"],
    );
    nm.give_ipv6(
        private_nm::WIRED,
        "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
        64,
        "fe80::1",
        &dns,
    );
    koemawm.rede(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the details and the saved network", |page| {
        page.says("192.168.100.200/24") && page.find("button", &format!("Esquecer {long}")).is_some()
    });
    // the question and the form open, then the window narrow
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", &format!("Esquecer {long}")).unwrap());
    koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    koemawm.narrow(&mut painel);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // Esc gives the keyboard back to the button, which opens the question again; Cancelar goes
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the question gone", |page| {
        page.find("button", "Esquecer").is_none()
    });
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Entrar em uma rede oculta…").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
    });
    koemawm.type_text(&mut painel, long);
    koemawm.until(&mut painel, &seen, "the longest name typed", |page| {
        text_box(page, "Nome da rede").is_some_and(|name| seen.text(&name) == long)
    });
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    assert_eq!(painel.ended, None);
}

/// The six methods of a company's network, in the order of the list.
const METHODS: [&str; 6] = ["PEAP", "TTLS", "TLS", "LEAP", "FAST", "PWD"];

impl Koemawm {
    /// Chooses `wanted` in the `at`-th list of the page: the list opened by a click, walked by
    /// the arrows from its first choice once the keyboard is in it, and closed by Enter.
    fn choose(&mut self, painel: &mut Painel, seen: &Seen, at: usize, choices: &[&str], wanted: &str) {
        let place = |name: &str| choices.iter().position(|choice| *choice == name).expect(name);
        let page = self.read(painel, seen);
        let now = page.all("combo box")[at].name.clone();
        if now == wanted {
            return;
        }
        seen.click(
            page.all("toggle button")
                .into_iter()
                .find(|b| b.name == now)
                .unwrap(),
        );
        // the open list has the keyboard on one of its rows, a row of no name of its own whose
        // label is a choice; before that, a key would go to the button
        self.until(painel, seen, "the keyboard in the open list", |page| {
            let nodes = page.nodes();
            (0..nodes.len()).any(|at| {
                nodes[at].focused
                    && nodes[at].role == "list item"
                    && (nodes[at + 1..].iter().take(3)).any(|n| choices.contains(&n.name.as_str()))
            })
        });
        // where the keyboard starts in an open list is GTK's business: from the first
        self.type_key(painel, HOME);
        for _ in 0..place(wanted) {
            self.type_key(painel, DOWN);
        }
        self.type_key(painel, ENTER);
        self.until(painel, seen, &format!("{wanted} chosen"), |page| {
            page.all("combo box")[at].name == wanted
        });
    }
}

/// The settings the fake was sent for the connection added last: section, then property.
fn sent_settings(
    nm: &private_nm::Nm,
) -> std::collections::HashMap<String, std::collections::HashMap<String, glib::Variant>> {
    nm.added().last().unwrap().get().expect("settings")
}

/// A company's network is joined from the Rede page by its
/// method, with the fields the method asks and no others; Conectar waits for the required ones
/// and says which; what NetworkManager is sent is what each method needs; nothing typed in a
/// secret field is on the screen reader's tree, in a description or in the Painel's log; Esc and
/// Cancelar empty the form.
#[test]
fn a_company_network_is_joined_from_the_rede_page_by_its_method_and_its_secrets_are_never_shown() {
    let company = |ssid: &[u8], strength| private_nm::ap_with(ssid, strength, 1, 0, private_nm::ENTERPRISE);
    let aps = vec![
        company(b"Matriz", 90),
        company(b"Filial", 80),
        company(b"Campus", 70),
    ];
    let (mut koemawm, mut painel, config, seen, fake) =
        open_network("rede-empresa", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the networks, free to click", |page| {
        ["Matriz", "Filial", "Campus"]
            .iter()
            .all(|name| page.find("button", name).is_some_and(|button| button.sensitive))
    });
    // a company's network says it is one, and not what the Ajustes rápidos say
    assert_eq!(
        seen.description(page.find("button", "Matriz").unwrap()),
        "com senha. de empresa"
    );
    let never_said = |koemawm: &mut Koemawm, painel: &mut Painel, word: &str| {
        let page = koemawm.read(painel, &seen);
        assert!(!page.dump().contains(word), "{}", page.dump());
        for node in page.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
        assert!(!log_of(&config).contains(word), "the Painel's log");
    };
    let connect = |page: &seen::Screen| page.find("button", "Conectar").cloned().expect("Conectar");
    let fields = |page: &seen::Screen| -> Vec<String> {
        (page.nodes().iter())
            .filter(|node| node.role == "text box")
            .map(|node| node.name.clone())
            .collect()
    };

    // PEAP, the usual one: the keyboard on the user, nothing sent before it can be
    seen.click(page.find("button", "Matriz").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the form, on the user", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused)
    });
    assert_eq!(page.all("combo box")[0].name, "PEAP");
    assert_eq!(page.all("combo box")[1].name, "MSCHAPv2");
    assert_eq!(
        fields(&page),
        ["Usuário", "Identidade anônima", "Senha", "Certificado da rede"]
    );
    assert!(page.says("Rede de empresa: Matriz"));
    assert!(!connect(&page).sensitive);
    assert_eq!(seen.description(&connect(&page)), "Digite o usuário");
    koemawm.type_text(&mut painel, "ana");
    let page = koemawm.until(&mut painel, &seen, "the user typed", |page| {
        seen.description(&connect(page)) == "Digite a senha"
    });
    assert!(!connect(&page).sensitive);
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha");
    koemawm.type_text(&mut painel, "segredoana");
    let page = koemawm.until(&mut painel, &seen, "the password typed", |page| {
        connect(page).sensitive
    });
    assert_ne!(seen.text(&text_box(&page, "Senha").unwrap()), "segredoana");
    never_said(&mut koemawm, &mut painel, "segredoana");
    // Esc closes the form and gives the keyboard back to the network; it opens again empty
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none() && page.find("button", "Matriz").is_some_and(|b| b.focused)
    });
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Matriz").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the form again, empty", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused && seen.text(&user).is_empty())
    });
    assert!(text_box(&page, "Senha").is_some_and(|field| seen.text(&field).is_empty()));
    koemawm.type_text(&mut painel, "ana");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha");
    koemawm.type_text(&mut painel, "segredoana");
    let page = koemawm.until(&mut painel, &seen, "typed", |page| connect(page).sensitive);
    seen.click(&connect(&page));
    koemawm.until(&mut painel, &seen, "connected", |page| {
        page.says("Conectado a Matriz") && page.find("button", "Conectar").is_none()
    });
    let settings = sent_settings(nm);
    assert_eq!(
        settings["802-11-wireless-security"]["key-mgmt"]
            .get::<String>()
            .as_deref(),
        Some("wpa-eap")
    );
    let dot1x = &settings["802-1x"];
    assert_eq!(dot1x["eap"].get::<Vec<String>>(), Some(vec!["peap".to_owned()]));
    assert_eq!(dot1x["identity"].get::<String>().as_deref(), Some("ana"));
    assert_eq!(dot1x["password"].get::<String>().as_deref(), Some("segredoana"));
    assert_eq!(dot1x["phase2-auth"].get::<String>().as_deref(), Some("mschapv2"));
    never_said(&mut koemawm, &mut painel, "segredoana");

    // TLS: no password, the user's certificate and key as paths, the key's password hidden
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Filial").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused && seen.text(&user).is_empty())
    });
    koemawm.choose(&mut painel, &seen, 0, &METHODS, "TLS");
    let page = koemawm.read(&mut painel, &seen);
    assert_eq!(
        fields(&page),
        [
            "Usuário",
            "Certificado da rede",
            "Certificado do usuário",
            "Chave do usuário",
            "Senha da chave"
        ]
    );
    assert_eq!(page.all("combo box").len(), 1, "no inner method");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Usuário");
    koemawm.type_text(&mut painel, "bia");
    let page = koemawm.until(&mut painel, &seen, "the user typed", |page| {
        seen.description(&connect(page)) == "Escolha o certificado do usuário"
    });
    assert!(!connect(&page).sensitive);
    // a path that is not whole is no path
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Certificado do usuário");
    koemawm.type_text(&mut painel, "bia.pem");
    let page = koemawm.until(&mut painel, &seen, "the relative path", |page| {
        seen.description(&connect(page)) == "Um arquivo é dado pelo caminho completo, de /"
    });
    assert!(!connect(&page).sensitive);
    for _ in 0.."bia.pem".len() {
        koemawm.type_key(&mut painel, BACKSPACE);
    }
    koemawm.type_text(&mut painel, "/certs/bia.pem");
    koemawm.until(&mut painel, &seen, "the key asked", |page| {
        seen.description(&connect(page)) == "Escolha a chave do usuário"
    });
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Chave do usuário");
    koemawm.type_text(&mut painel, "/certs/bia.key");
    let page = koemawm.until(&mut painel, &seen, "free", |page| connect(page).sensitive);
    assert_eq!(seen.description(&connect(&page)), "");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha da chave");
    koemawm.type_text(&mut painel, "segredochave");
    koemawm.until(&mut painel, &seen, "the key's password typed", |page| {
        text_box(page, "Senha da chave").is_some_and(|field| !seen.text(&field).is_empty())
    });
    never_said(&mut koemawm, &mut painel, "segredochave");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "connected", |page| {
        page.says("Conectado a Filial") && page.find("button", "Conectar").is_none()
    });
    let settings = sent_settings(nm);
    let dot1x = &settings["802-1x"];
    assert_eq!(dot1x["eap"].get::<Vec<String>>(), Some(vec!["tls".to_owned()]));
    assert_eq!(dot1x["identity"].get::<String>().as_deref(), Some("bia"));
    assert_eq!(
        dot1x["client-cert"].get::<Vec<u8>>(),
        Some(b"file:///certs/bia.pem\0".to_vec())
    );
    assert_eq!(
        dot1x["private-key"].get::<Vec<u8>>(),
        Some(b"file:///certs/bia.key\0".to_vec())
    );
    assert_eq!(
        dot1x["private-key-password"].get::<String>().as_deref(),
        Some("segredochave")
    );
    assert!(!dot1x.contains_key("password") && !dot1x.contains_key("ca-cert"));
    never_said(&mut koemawm, &mut painel, "segredochave");

    // FAST: the provisioning is on by default, so the login alone is enough; Cancelar empties
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Campus").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused)
    });
    koemawm.choose(&mut painel, &seen, 0, &METHODS, "FAST");
    let page = koemawm.read(&mut painel, &seen);
    assert_eq!(
        fields(&page),
        [
            "Usuário",
            "Identidade anônima",
            "Senha",
            "Certificado da rede",
            "Arquivo PAC"
        ]
    );
    assert_eq!(
        page.all("combo box").len(),
        3,
        "the method, the inner one and the provisioning"
    );
    assert_eq!(page.all("combo box")[2].name, "Anônimo");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Usuário");
    koemawm.type_text(&mut painel, "caio");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Senha");
    koemawm.type_text(&mut painel, "segredocaio");
    koemawm.until(&mut painel, &seen, "free", |page| connect(page).sensitive);
    // with the provisioning off, the PAC file is what it needs
    koemawm.choose(
        &mut painel,
        &seen,
        2,
        &["Desligado", "Anônimo", "Autenticado", "Os dois"],
        "Desligado",
    );
    let page = koemawm.until(&mut painel, &seen, "the PAC asked", |page| {
        seen.description(&connect(page)) == "Escolha o arquivo PAC ou deixe o provisionamento ligado"
    });
    assert!(!connect(&page).sensitive);
    koemawm.choose(
        &mut painel,
        &seen,
        2,
        &["Desligado", "Anônimo", "Autenticado", "Os dois"],
        "Autenticado",
    );
    koemawm.until(&mut painel, &seen, "free again", |page| connect(page).sensitive);
    never_said(&mut koemawm, &mut painel, "segredocaio");
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Cancelar").unwrap());
    koemawm.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });
    assert_eq!(
        calls_of(nm, "AddAndActivateConnection"),
        2,
        "Cancelar sent nothing"
    );
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Campus").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the form, empty and PEAP again", |page| {
        text_box(page, "Usuário").is_some_and(|user| user.focused && seen.text(&user).is_empty())
    });
    assert_eq!(page.all("combo box")[0].name, "PEAP");
    assert!(text_box(&page, "Senha").is_some_and(|field| seen.text(&field).is_empty()));
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });

    // saving is not free: the network is dimmed, as it was before this page asked a login
    nm.permissions_change(Some("auth"));
    let page = koemawm.until(&mut painel, &seen, "dimmed", |page| {
        page.find("button", "Campus")
            .is_some_and(|button| !button.sensitive)
    });
    assert_eq!(painel.ended, None, "{}", page.dump());
}

/// How many times the fake NetworkManager was asked `method`.
fn calls_of(nm: &private_nm::Nm, method: &str) -> usize {
    (nm.service.calls().iter())
        .filter(|call| call.ends_with(&format!(" {method}")))
        .count()
}

/// The form with the most fields (EAP-FAST, then EAP-TLS) and
/// file paths as long as they come, in a window 700 px wide: the Painel stays in its narrow mode
/// and the keyboard still works there; a file's path is typed in its field (the file chooser has
/// its own button, not tested here).
#[test]
fn the_company_form_with_long_paths_fits_a_narrow_window() {
    let aps = vec![private_nm::ap_with(
        b"Matriz com um nome muito longo",
        90,
        1,
        0,
        private_nm::ENTERPRISE,
    )];
    let (mut koemawm, mut painel, _, seen, _fake) =
        open_network("rede-empresa-estreita", Some(true), false, aps, &[]);
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the network", |page| {
        page.find("button", "Matriz com um nome muito longo")
            .is_some_and(|b| b.sensitive)
    });
    seen.click(page.find("button", "Matriz com um nome muito longo").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        page.find("button", "Conectar").is_some()
    });
    koemawm.choose(&mut painel, &seen, 0, &METHODS, "FAST");
    koemawm.narrow(&mut painel);
    let width = |koemawm: &Koemawm| koemawm.state.space.elements().next().unwrap().geometry().size.w;
    assert!(width(&koemawm) <= 700, "{}", width(&koemawm));
    let long = "/home/ana/documentos/certificados/da/empresa/com/um/caminho/muito/longo/mesmo.pem";
    for field in [
        "Usuário",
        "Identidade anônima",
        "Certificado da rede",
        "Arquivo PAC",
    ] {
        koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", field);
        koemawm.type_text(&mut painel, long);
        koemawm.until(&mut painel, &seen, "typed", |page| {
            text_box(page, field).is_some_and(|text| seen.text(&text) == long)
        });
        assert!(width(&koemawm) <= 700, "{field}: {}", width(&koemawm));
    }
    // every control of the form is still on the page: with the password typed, the keyboard
    // reaches Conectar
    // (Senha comes before the paths in the keyboard's order, so back from the last one)
    koemawm.back_to(&mut painel, &seen, "text box", "Senha");
    koemawm.type_text(&mut painel, "segredo");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "button", "Conectar");
    // TLS has the paths of the user's certificate and key
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the form gone", |page| {
        page.find("button", "Conectar").is_none()
    });
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Matriz com um nome muito longo").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        page.find("button", "Conectar").is_some()
    });
    koemawm.choose(&mut painel, &seen, 0, &METHODS, "TLS");
    for field in ["Certificado do usuário", "Chave do usuário", "Senha da chave"] {
        koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", field);
        koemawm.type_text(&mut painel, long);
        koemawm.until(&mut painel, &seen, "typed", |page| {
            text_box(page, field).is_some_and(|text| !seen.text(&text).is_empty())
        });
        assert!(width(&koemawm) <= 700, "{field}: {}", width(&koemawm));
    }
    koemawm.type_key(&mut painel, ESC);
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Rede page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide, with the networks of a street,
/// one in use, the details of the connections, and in turn the field of a new network's password, the
/// hidden network's form and the question before forgetting open. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_rede_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let aps = vec![
        private_nm::ap(b"Casa", 90, true),
        private_nm::ap(b"Uma rede com um nome muito longo", 70, true),
        private_nm::ap(b"Mercado", 40, false),
        private_nm::ap(b"Vizinho", 10, true),
        private_nm::ap_with(b"Matriz", 60, 1, 0, private_nm::ENTERPRISE),
    ];
    let (mut koemawm, mut painel, config, seen, fake) =
        open_network("fotos-rede", Some(true), true, aps, &[(b"Casa", true)]);
    koemawm.rede(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the networks", |page| {
        page.find("button", "Casa").is_some_and(|casa| casa.sensitive)
    });
    seen.click(page.find("button", "Casa").unwrap());
    koemawm.until(&mut painel, &seen, "connected", |page| {
        page.says("Conectado a Casa")
    });
    // what the connections have, on the cable and on the Wi-Fi
    fake.nm.give_ipv4(
        private_nm::WIRED,
        "192.168.0.5",
        24,
        "192.168.0.1",
        &["1.1.1.1", "8.8.8.8"],
    );
    let dns = "2001:4860:4860::8888"
        .parse::<std::net::Ipv6Addr>()
        .unwrap()
        .octets();
    fake.nm
        .give_ipv6(private_nm::WIRED, "fd00::5", 64, "fd00::1", &[dns]);
    fake.nm
        .give_ipv4(private_nm::WIFI, "10.0.0.7", 8, "10.0.0.1", &["10.0.0.1"]);
    koemawm.until(&mut painel, &seen, "the details", |page| {
        page.says("10.0.0.7/8") && page.says("192.168.0.5/24")
    });
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        // each state of the page, one open at a time, in both Temas
        for state in [
            "senha",
            "oculta",
            "esquecer",
            "detalhes",
            "empresa-peap",
            "empresa-tls",
            "empresa-fast",
        ] {
            let page = koemawm.read(&mut painel, &seen);
            match state {
                "senha" => {
                    seen.click(page.find("button", "Vizinho").unwrap());
                    koemawm.until(&mut painel, &seen, "the password's field", |page| {
                        page.find("button", "Conectar").is_some()
                    });
                }
                "oculta" => {
                    koemawm.type_key(&mut painel, ESC);
                    koemawm.until(&mut painel, &seen, "the field gone", |page| {
                        page.find("button", "Conectar").is_none()
                    });
                    let page = koemawm.read(&mut painel, &seen);
                    seen.click(page.find("button", "Entrar em uma rede oculta…").unwrap());
                    koemawm.until(&mut painel, &seen, "the form", |page| {
                        text_box(page, "Nome da rede").is_some_and(|name| name.focused)
                    });
                    koemawm.type_text(&mut painel, "minha rede");
                    koemawm.until(&mut painel, &seen, "the name typed", |page| {
                        text_box(page, "Nome da rede").is_some_and(|name| seen.text(&name) == "minha rede")
                    });
                }
                "esquecer" => {
                    koemawm.type_key(&mut painel, ESC);
                    koemawm.until(&mut painel, &seen, "the form gone", |page| {
                        page.find("button", "Conectar").is_none()
                    });
                    let page = koemawm.read(&mut painel, &seen);
                    seen.click(page.find("button", "Esquecer Casa").unwrap());
                    koemawm.until(&mut painel, &seen, "the question", |page| {
                        page.says("Esquecer Casa?")
                    });
                }
                "detalhes" => {
                    koemawm.type_key(&mut painel, ESC);
                    koemawm.until(&mut painel, &seen, "the question gone", |page| {
                        !page.says("Esquecer Casa?")
                    });
                }
                // a company's form, in three methods: filled as far as it shows each one's fields
                "empresa-peap" => {
                    seen.click(page.find("button", "Matriz").unwrap());
                    koemawm.until(&mut painel, &seen, "the company's form", |page| {
                        text_box(page, "Usuário").is_some_and(|user| user.focused)
                    });
                    koemawm.type_text(&mut painel, "ana");
                    koemawm.until(&mut painel, &seen, "the user typed", |page| {
                        text_box(page, "Usuário").is_some_and(|user| seen.text(&user) == "ana")
                    });
                }
                "empresa-tls" => {
                    koemawm.choose(&mut painel, &seen, 0, &METHODS, "TLS");
                    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Certificado do usuário");
                    koemawm.type_text(&mut painel, "/home/ana/certificados/ana.pem");
                    koemawm.until(&mut painel, &seen, "the path typed", |page| {
                        text_box(page, "Certificado do usuário")
                            .is_some_and(|path| !seen.text(&path).is_empty())
                    });
                }
                _ => {
                    koemawm.choose(&mut painel, &seen, 0, &METHODS, "FAST");
                    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Arquivo PAC");
                    koemawm.type_text(&mut painel, "/home/ana/certificados/ana.pac");
                    koemawm.until(&mut painel, &seen, "the path typed", |page| {
                        text_box(page, "Arquivo PAC").is_some_and(|path| !seen.text(&path).is_empty())
                    });
                }
            }
            for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
                std::fs::write(config.join("appearance.toml"), look).unwrap();
                koemawm.wait(&mut painel, Duration::from_secs(1));
                let output = koemawm.outputs[0].clone();
                // the first state keeps its old name: the field of a new network's password
                let name = match state {
                    "senha" => format!("painel-rede-{scheme}-{width}"),
                    _ => format!("painel-rede-{state}-{scheme}-{width}"),
                };
                camera.take(&mut koemawm.state, &output, &name);
            }
        }
        // the next width starts from the page with nothing open
        koemawm.type_key(&mut painel, ESC);
        koemawm.until(&mut painel, &seen, "the form gone", |page| {
            page.find("button", "Conectar").is_none()
        });
    }
    // the service gone: the page dimmed and saying so
    fake.nm.service.quit();
    koemawm.until(&mut painel, &seen, "the service gone", |page| {
        page.says("O serviço de rede não está rodando")
    });
    let output = koemawm.outputs[0].clone();
    koemawm.wait(&mut painel, Duration::from_secs(1));
    camera.take(&mut koemawm.state, &output, "painel-rede-sem-servico-estreita");
}

/// A company's network with no certificate of its own is checked against the system's trusted
/// ones; not checking it is a box ticked on purpose, which says its danger, and a certificate
/// given takes the box away.
#[test]
fn a_company_network_checks_its_server_unless_told_not_to_and_says_the_danger() {
    let company = |ssid: &[u8], strength| private_nm::ap_with(ssid, strength, 1, 0, private_nm::ENTERPRISE);
    let aps = vec![
        company(b"Matriz", 90),
        company(b"Filial", 80),
        company(b"Campus", 70),
    ];
    let (mut koemawm, mut painel, _, seen, fake) = open_network("rede-servidor", Some(true), false, aps, &[]);
    let nm = &fake.nm;
    let box_name = "Não conferir o servidor";
    let danger = "Sem conferir o servidor, uma rede falsa com o mesmo nome pode pegar a sua senha.";
    koemawm.rede(&mut painel, &seen);
    // the user and the password of `network`, typed in its form
    let fill = |koemawm: &mut Koemawm, painel: &mut Painel, network: &str| {
        let page = koemawm.until(painel, &seen, &format!("{network}, free to click"), |page| {
            page.find("button", network)
                .is_some_and(|button| button.sensitive)
        });
        seen.click(page.find("button", network).unwrap());
        koemawm.until(painel, &seen, "the form, on the user", |page| {
            text_box(page, "Usuário").is_some_and(|user| user.focused)
        });
        koemawm.type_text(painel, "ana");
        koemawm.tab_until(painel, &seen, &[TAB], "text box", "Senha");
        koemawm.type_text(painel, "segredoana");
        koemawm.until(painel, &seen, "Conectar free", |page| {
            page.find("button", "Conectar")
                .is_some_and(|button| button.sensitive)
        })
    };
    let sent = |koemawm: &mut Koemawm, painel: &mut Painel, count: usize| {
        koemawm.settle(painel, "the network asked", |_| nm.added().len() == count);
        let settings: std::collections::HashMap<String, std::collections::HashMap<String, glib::Variant>> =
            nm.added()[count - 1].get().expect("settings");
        settings["802-1x"]
            .get("system-ca-certs")
            .and_then(|value| value.get::<bool>())
    };

    // no certificate: the system's trusted ones check the server, the box unticked
    let page = fill(&mut koemawm, &mut painel, "Matriz");
    let check = page
        .find("checkbox", box_name)
        .unwrap_or_else(|| panic!("the box in\n{}", page.dump()));
    assert!(!check.chosen);
    assert!(!page.says(danger));
    seen.click(page.find("button", "Conectar").unwrap());
    assert_eq!(sent(&mut koemawm, &mut painel, 1), Some(true));

    // ticked on purpose: the danger said, and the server not checked
    fill(&mut koemawm, &mut painel, "Filial");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "checkbox", box_name);
    koemawm.type_key(&mut painel, SPACE);
    let page = koemawm.until(&mut painel, &seen, "the danger said", |page| page.says(danger));
    seen.click(page.find("button", "Conectar").unwrap());
    assert_eq!(sent(&mut koemawm, &mut painel, 2), None);

    // a certificate of the network's own: no box, no danger
    fill(&mut koemawm, &mut painel, "Campus");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "text box", "Certificado da rede");
    koemawm.type_text(&mut painel, "/certs/ca.pem");
    let page = koemawm.until(&mut painel, &seen, "the box gone", |page| {
        page.find("checkbox", box_name).is_none()
    });
    assert!(!page.says(danger));
    assert_eq!(painel.ended, None);
}

/// A fake BlueZ on the Painel's system bus, both gone with the test.
struct FakeBluetooth {
    bluez: private_bluez::Bluez,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and a fake BlueZ on
/// it (see `Bluez::start` for the arguments), before the Painel starts.
fn open_bluetooth(
    name: &str,
    power_state: Option<&str>,
    devices: Vec<private_objects::Interfaces>,
) -> (Koemawm, Painel, PathBuf, Seen, FakeBluetooth) {
    let mut fake = None;
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let bluez = private_bluez::Bluez::start(&bus.address, power_state, devices);
        fake = Some(FakeBluetooth { bluez, _bus: bus });
    });
    (koemawm, painel, config, seen, fake.unwrap())
}

/// A device with its address, as BlueZ lists a paired one.
fn paired(alias: &str, icon: &str, connected: bool, n: u8) -> private_objects::Interfaces {
    let address = format!("AA:BB:CC:00:00:{n:02X}");
    private_bluez::with(
        private_bluez::device(alias, icon, true, connected),
        "Address",
        glib::Variant::from(address.as_str()),
    )
}

impl Koemawm {
    /// The Bluetooth page, chosen by the search, once it shows the switch.
    fn bluetooth(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "bluetooth");
        self.until(painel, seen, "the Bluetooth page", |page| {
            page.find("switch", "Bluetooth").is_some()
        })
    }
}

/// The Painel started by the tests is on the system bus of its test; without
/// a bus started, the Bluetooth page says the service is absent and dims its switch.
#[test]
fn the_bluetooth_page_without_the_service_is_dimmed_and_says_so() {
    let (mut koemawm, mut painel, _, seen) = open_seen("bluetooth-sem-barramento", |_| {});
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the service absent", |page| {
        page.says("O serviço de Bluetooth não está rodando")
    });
    assert!(
        !page.find("switch", "Bluetooth").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// The Bluetooth page against a fake BlueZ: the paired devices show once each,
/// as plain text, with their kind, address and battery (only for the one that tells it); a click
/// connects or disconnects; a refusal is shown in BlueZ's words; the switch switches, with the
/// keyboard too; BlueZ leaving and coming back is followed.
#[test]
fn the_bluetooth_page_follows_bluez_switches_connects_and_disconnects() {
    use private_bluez::{Connect, device};
    let devices = vec![
        paired("Fone", "audio-headset", true, 1),
        paired("<b>Teclado</b>", "input-keyboard", false, 2),
        device("De passagem", "phone", false, false),
    ];
    let (mut koemawm, mut painel, _, seen, fake) = open_bluetooth("bluetooth-pagina", Some("on"), devices);
    let bluez = &fake.bluez;
    let switch = |page: &seen::Screen| page.find("switch", "Bluetooth").cloned().expect("the switch");
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the paired devices, free to click", |page| {
        page.find("button", "Desconectar Fone")
            .is_some_and(|b| b.sensitive)
            && page
                .find("button", "Conectar <b>Teclado</b>")
                .is_some_and(|b| b.sensitive)
            && page.says("Conectado a Fone")
    });
    assert!(page.says("Sistema"), "the group of the page");
    assert!(switch(&page).chosen && switch(&page).sensitive, "{}", page.dump());
    // a name is from the device: text, never markup; one not paired is not listed
    assert!(page.says("<b>Teclado</b>"), "{}", page.dump());
    assert!(page.find("button", "Conectar De passagem").is_none());
    // the details: the kind and the address, and the battery only once the device tells it
    assert!(
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01"),
        "{}",
        page.dump()
    );
    assert!(page.says("Teclado · AA:BB:CC:00:00:02"), "{}", page.dump());
    bluez.set_battery(1, Some(80));
    koemawm.until(&mut painel, &seen, "the battery", |page| {
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01 · Bateria 80%")
            && !(page.names("label").iter())
                .any(|label| label.contains("Teclado ·") && label.contains("Bateria"))
    });
    bluez.set_battery(1, None);
    koemawm.until(&mut painel, &seen, "the battery gone", |page| {
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01")
    });

    // a click connects: trying for a while, then connected
    bluez.script.lock().unwrap().connect = Connect::Waits;
    seen.click(page.find("button", "Conectar <b>Teclado</b>").unwrap());
    koemawm.until(&mut painel, &seen, "connecting", |page| {
        page.find("button", "Conectando…")
            .is_some_and(|button| !button.sensitive)
    });
    bluez.script.lock().unwrap().connect = Connect::Works;
    let page = koemawm.until(&mut painel, &seen, "connected", |page| {
        page.find("button", "Desconectar <b>Teclado</b>").is_some() && page.says("2 aparelhos conectados")
    });
    // a click on one connected disconnects it
    seen.click(page.find("button", "Desconectar Fone").unwrap());
    let page = koemawm.until(&mut painel, &seen, "disconnected", |page| {
        page.find("button", "Conectar Fone").is_some() && page.says("Conectado a <b>Teclado</b>")
    });
    assert!(!bluez.connected(1) && bluez.connected(2));
    // a refusal says why
    bluez.script.lock().unwrap().connect = Connect::Fails("br-connection-page-timeout");
    seen.click(page.find("button", "Conectar Fone").unwrap());
    koemawm.until(&mut painel, &seen, "the failure", |page| {
        page.says("Não foi possível conectar a Fone. Deixe-o ligado e perto, e tente de novo.")
            && page.find("button", "Conectar Fone").is_some_and(|b| b.sensitive)
    });
    bluez.script.lock().unwrap().connect = Connect::Works;

    // switched off: BlueZ is asked, the devices go
    let page = koemawm.read(&mut painel, &seen);
    seen.click(&switch(&page));
    koemawm.until(&mut painel, &seen, "off, without the devices", |page| {
        !bluez.powered() && page.says("Desligado") && page.find("button", "Conectar Fone").is_none()
    });
    // and on again with the keyboard, which the search brings to the page's first control
    koemawm.bluetooth(&mut painel, &seen);
    koemawm.focus_on(&mut painel, &seen, "Bluetooth");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "on again", |page| {
        bluez.powered() && page.find("button", "Conectar Fone").is_some()
    });

    // BlueZ goes with the page open: dimmed, saying so; and comes back
    bluez.service.quit();
    koemawm.until(&mut painel, &seen, "the service gone", |page| {
        page.says("O serviço de Bluetooth não está rodando") && !switch(page).sensitive
    });
    let _again = private_bluez::Bluez::start(
        &fake._bus.address,
        Some("on"),
        vec![paired("Caixa", "audio-card", false, 7)],
    );
    koemawm.until(&mut painel, &seen, "the service back", |page| {
        page.find("button", "Conectar Caixa").is_some() && switch(page).sensitive
    });
    assert_eq!(painel.ended, None);
}

/// A paired device is forgotten after a question: Esc and Cancelar forget
/// nothing and give the keyboard back to the Esquecer of the device; Esquecer calls
/// `RemoveDevice` and the list follows; a refusal says why.
#[test]
fn a_paired_bluetooth_device_is_forgotten_after_a_question() {
    let devices = vec![
        paired("Fone", "audio-headset", false, 1),
        paired("Teclado", "input-keyboard", true, 2),
    ];
    let (mut koemawm, mut painel, _, seen, fake) = open_bluetooth("bluetooth-esquecer", Some("on"), devices);
    let bluez = &fake.bluez;
    let removes = || {
        (bluez.service.calls().iter())
            .filter(|call| call.ends_with(" RemoveDevice"))
            .count()
    };
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "both, free to forget", |page| {
        ["Esquecer Fone", "Esquecer Teclado"]
            .iter()
            .all(|name| page.find("button", name).is_some_and(|b| b.sensitive))
    });
    assert!(page.find("button", "Esquecer").is_none(), "no question yet");

    // a question first, the keyboard on the safe answer; Esc forgets nothing
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    koemawm.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.says("Esquecer Fone?") && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(
        &mut painel,
        &seen,
        "the question gone, the keyboard back",
        |page| {
            !page.says("Esquecer Fone?") && page.find("button", "Esquecer Fone").is_some_and(|b| b.focused)
        },
    );
    assert_eq!(removes(), 0);

    // Cancelar forgets nothing either
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    koemawm.until(&mut painel, &seen, "the question gone", |page| {
        page.find("button", "Esquecer").is_none()
    });
    assert_eq!(removes(), 0);

    // a refusal: its words, the device stays
    bluez.script.lock().unwrap().remove_fails = Some("not-ready");
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Esquecer").unwrap());
    koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível esquecer Fone.") && page.find("button", "Esquecer Fone").is_some()
    });

    // yes: RemoveDevice, and the list follows
    bluez.script.lock().unwrap().remove_fails = None;
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Esquecer Fone").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question again", |page| {
        page.find("button", "Esquecer").is_some()
    });
    seen.click(page.find("button", "Esquecer").unwrap());
    koemawm.until(&mut painel, &seen, "forgotten", |page| {
        page.find("button", "Esquecer Fone").is_none() && page.find("button", "Esquecer").is_none()
    });
    assert_eq!(removes(), 2);
    assert!(!bluez.service.tree().contains_key(&private_bluez::device_path(1)));
    let page = koemawm.read(&mut painel, &seen);
    assert!(page.find("button", "Esquecer Teclado").is_some());
    assert_eq!(painel.ended, None);
}

/// Long names from the devices do not widen the page: in a window as narrow
/// as the monitor the Painel keeps its sidebar of icons, and the page works from the keyboard
/// alone, down to the question before forgetting.
#[test]
fn the_bluetooth_page_works_from_the_keyboard_in_a_narrow_window() {
    let long = "Um aparelho com um nome muito, muito, muito longo mesmo";
    let devices = vec![
        paired(long, "audio-headset", true, 1),
        paired("Teclado", "input-keyboard", false, 2),
    ];
    let (mut koemawm, mut painel, _, seen, _fake) = open_bluetooth("bluetooth-estreita", Some("on"), devices);
    koemawm.bluetooth(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the devices", |page| {
        page.find("button", &format!("Desconectar {long}")).is_some()
    });
    koemawm.narrow(&mut painel);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    // from the switch, by Tab, to the long name's Esquecer, and the question on Cancelar
    koemawm.focus_on(&mut painel, &seen, "Bluetooth");
    let forget = format!("Esquecer {long}");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "button", &forget);
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the question, on Cancelar", |page| {
        page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "the keyboard back on Esquecer", |page| {
        page.find("button", &forget).is_some_and(|b| b.focused) && page.find("button", "Cancelar").is_none()
    });
    // and Space on the button before it disconnects the device
    koemawm.tab_until(
        &mut painel,
        &seen,
        &[SHIFT, TAB],
        "button",
        &format!("Desconectar {long}"),
    );
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "disconnected", |page| {
        page.find("button", &format!("Conectar {long}")).is_some()
    });
    assert_eq!(painel.ended, None);
}

impl Koemawm {
    /// Types `digits` (0 to 9) on the top row of a US keyboard.
    fn type_digits(&mut self, painel: &mut Painel, digits: &str) {
        for digit in digits.chars() {
            let n = digit.to_digit(10).expect("a digit");
            self.type_key(painel, if n == 0 { 11 } else { n + 1 });
        }
    }
}

/// [`open_bluetooth`] with a paired device, and `found` (by number, from 4) coming up once a
/// client looks for devices, as BlueZ finds them.
fn open_pairing(
    name: &str,
    found: Vec<(u8, private_objects::Interfaces)>,
) -> (Koemawm, Painel, PathBuf, Seen, FakeBluetooth) {
    let devices = vec![paired("Fone", "audio-headset", false, 1)];
    let opened = open_bluetooth(name, Some("on"), devices);
    let appear = found
        .into_iter()
        .map(|(n, device)| (private_bluez::device_path(n), device));
    opened.4.bluez.script.lock().unwrap().appear = appear.collect();
    opened
}

/// What is not the Painel's to show of a pairing: nowhere in the reading of the screen, in a
/// description, or in the Painel's log.
fn never_said_of(koemawm: &mut Koemawm, painel: &mut Painel, seen: &Seen, config: &Path, word: &str) {
    let page = koemawm.read(painel, seen);
    assert!(!page.dump().contains(word), "{}", page.dump());
    for node in page.nodes() {
        assert!(!seen.description(node).contains(word), "{node:?}");
    }
    assert!(!log_of(config).contains(word), "the Painel's log");
}

/// The Painel is BlueZ's agent and looks for devices, visible to
/// them, only while the Bluetooth page is shown: another page, the radio off, the page again.
#[test]
fn the_painel_registers_the_agent_and_looks_for_devices_only_while_the_bluetooth_page_is_shown() {
    let found = vec![(4, private_bluez::device("Celular", "phone", false, false))];
    let (mut koemawm, mut painel, _, seen, fake) = open_pairing("bluetooth-agente-pagina", found);
    let bluez = &fake.bluez;
    let given_back = || !bluez.agent().0 && !bluez.discovering() && !bluez.discoverable();
    assert!(
        bluez.events().is_empty(),
        "nothing asked of BlueZ before the page is shown"
    );
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(
        &mut painel,
        &seen,
        "the agent, the discovery, the visibility",
        |page| {
            bluez.agent() == (true, true)
                && bluez.discovering()
                && bluez.discoverable()
                && page.find("button", "Parear Celular").is_some_and(|b| b.sensitive)
        },
    );
    // a section of its own, the device by its name and kind, the paired ones apart
    assert!(page.says("Aparelhos por perto"), "{}", page.dump());
    assert!(page.says("Celular"), "{}", page.dump());
    assert!(page.find("button", "Conectar Fone").is_some());

    // another page: all given back
    koemawm.go(&mut painel, &seen, "claro ou escuro");
    koemawm.until(&mut painel, &seen, "all given back", |_| given_back());
    let events = bluez.events();
    assert!(events.contains(&"StopDiscovery".to_owned()), "{events:?}");
    assert_eq!(
        events.last().map(String::as_str),
        Some("UnregisterAgent"),
        "{events:?}"
    );

    // and the page again: asked again
    koemawm.bluetooth(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "asked again", |page| {
        bluez.agent() == (true, true)
            && bluez.discovering()
            && bluez.discoverable()
            && page.find("button", "Parear Celular").is_some()
    });

    // the radio off: given back, the section gone, the page still there
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("switch", "Bluetooth").unwrap());
    let page = koemawm.until(&mut painel, &seen, "off, all given back", |page| {
        !bluez.powered() && given_back() && !page.says("Aparelhos por perto")
    });
    assert!(page.says("Desligado"), "{}", page.dump());
    // and on again, with the page shown: asked again by itself
    seen.click(page.find("switch", "Bluetooth").unwrap());
    koemawm.until(&mut painel, &seen, "on, asked again", |page| {
        bluez.powered() && bluez.agent().0 && bluez.discovering() && page.says("Aparelhos por perto")
    });
    assert_eq!(painel.ended, None);
}

/// A pairing that asks to compare a code: the page says which
/// and the keyboard is on Parear; Esc and Cancelar answer Rejected and say so in plain words;
/// Parear pairs, trusts and connects, and the device moves to the paired ones.
#[test]
fn a_bluetooth_device_is_paired_after_comparing_a_code_and_cancelar_or_esc_refuses_it() {
    let found = vec![
        (4, private_bluez::device("Celular", "phone", false, false)),
        (5, private_bluez::device("Caixa", "audio-card", false, false)),
    ];
    let (mut koemawm, mut painel, config, seen, fake) = open_pairing("bluetooth-parear-codigo", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Confirm(123_456));
    bluez.pairing(5, private_bluez::Pairing::Confirm(7));
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "both found", |page| {
        page.find("button", "Parear Celular").is_some() && page.find("button", "Parear Caixa").is_some()
    });
    assert!(page.find("button", "Parear").is_none(), "no question yet");

    // Esc refuses
    seen.click(page.find("button", "Parear Caixa").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question, on Parear", |page| {
        page.says("Confirme que o código 000007 aparece em Caixa")
            && page.find("button", "Parear").is_some_and(|b| b.focused)
            && page.find("button", "Pareando…").is_some()
    });
    assert!(page.find("button", "Cancelar").is_some());
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "refused, in plain words", |page| {
        page.says("O pareamento foi cancelado.")
            && page.find("button", "Parear").is_none()
            && page.find("button", "Parear Caixa").is_some_and(|b| b.sensitive)
    });
    assert_eq!(bluez.answers(), ["RequestConfirmation org.bluez.Error.Rejected"]);

    // Cancelar refuses
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Parear Caixa").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question again", |page| {
        page.find("button", "Cancelar").is_some()
    });
    assert!(
        !page.says("O pareamento foi cancelado."),
        "a new try takes the old error away"
    );
    seen.click(page.find("button", "Cancelar").unwrap());
    koemawm.until(&mut painel, &seen, "refused again", |page| {
        page.says("O pareamento foi cancelado.") && page.find("button", "Cancelar").is_none()
    });
    assert_eq!(bluez.answers().len(), 2);
    assert!(!bluez.events().iter().any(|event| event.starts_with("Trusted")));

    // Parear, from the keyboard: Enter on the button the keyboard is on
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Parear Celular").unwrap());
    koemawm.until(&mut painel, &seen, "the question, on Parear", |page| {
        page.says("Confirme que o código 123456 aparece em Celular")
            && page.find("button", "Parear").is_some_and(|b| b.focused)
    });
    koemawm.type_key(&mut painel, ENTER);
    let page = koemawm.until(&mut painel, &seen, "paired, trusted and connected", |page| {
        page.find("button", "Desconectar Celular").is_some()
            && page.find("button", "Parear Celular").is_none()
            && page.find("button", "Parear").is_none()
    });
    assert!(
        page.find("button", "Parear Caixa").is_some(),
        "the other stays found"
    );
    assert_eq!(bluez.answers()[2], "RequestConfirmation ok");
    assert_eq!(bluez.answers().len(), 3, "each question answered once");
    assert!(
        bluez
            .events()
            .contains(&format!("Trusted {}", private_bluez::device_path(4)))
    );
    assert!(bluez.connected(4));
    assert_eq!(painel.ended, None);
    let log = log_of(&config);
    assert!(!log.contains("CRITICAL") && !log.contains("panicked"), "{log}");
}

/// A PIN is typed from the keyboard in a field that hides it;
/// Parear waits for one of 1 to 16 characters; a wrong one is refused by the device and said in
/// plain words; the PIN is never in the reading of the screen, a description or the Painel's log,
/// and the field is empty when the question comes again.
#[test]
fn a_bluetooth_pin_is_typed_from_the_keyboard_and_is_never_shown_or_logged() {
    let found = vec![(
        4,
        private_bluez::device("Fone antigo", "audio-headset", false, false),
    )];
    let (mut koemawm, mut painel, config, seen, fake) = open_pairing("bluetooth-parear-pin", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Pin("0000"));
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Fone antigo").is_some()
    });
    seen.click(page.find("button", "Parear Fone antigo").unwrap());
    let question = "Digite o PIN de Fone antigo";
    let parear = |page: &seen::Screen| page.find("button", "Parear").cloned().expect("Parear");
    let page = koemawm.until(&mut painel, &seen, "the question, on the field", |page| {
        text_box(page, question).is_some_and(|field| field.focused)
    });
    assert!(page.says(question));
    // nothing typed: nothing to send
    assert!(!parear(&page).sensitive);
    assert_eq!(seen.description(&parear(&page)), "O PIN tem de 1 a 16 caracteres");

    // a wrong PIN: sent from the keyboard, refused by the device
    koemawm.type_digits(&mut painel, "1234");
    let page = koemawm.until(&mut painel, &seen, "typed", |page| parear(page).sensitive);
    let field = text_box(&page, question).unwrap();
    assert_ne!(seen.text(&field), "1234", "hidden");
    never_said_of(&mut koemawm, &mut painel, &seen, &config, "1234");
    koemawm.type_key(&mut painel, ENTER);
    let page = koemawm.until(
        &mut painel,
        &seen,
        "refused by the device, in plain words",
        |page| {
            page.says("Não foi possível parear: o código não confere ou o aparelho recusou.")
                && text_box(page, question).is_none()
        },
    );
    assert!(
        !page.says("refused") && !page.says("org.bluez"),
        "{}",
        page.dump()
    );
    never_said_of(&mut koemawm, &mut painel, &seen, &config, "1234");

    // the question again: the field is empty; the right PIN pairs
    seen.click(page.find("button", "Parear Fone antigo").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question again, empty", |page| {
        text_box(page, question).is_some_and(|field| field.focused && seen.text(&field).is_empty())
    });
    assert!(!parear(&page).sensitive);
    koemawm.type_digits(&mut painel, "0000");
    never_said_of(&mut koemawm, &mut painel, &seen, &config, "0000");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "paired", |page| {
        page.find("button", "Desconectar Fone antigo").is_some() && text_box(page, question).is_none()
    });
    assert_eq!(bluez.answers(), ["RequestPinCode ok", "RequestPinCode ok"]);
    never_said_of(&mut koemawm, &mut painel, &seen, &config, "0000");
    assert_eq!(painel.ended, None);
}

/// A code shown to type on the device has only Cancelar; a device
/// that starts a pairing with no code is asked about (Cancelar has the keyboard, Esc refuses);
/// BlueZ's `Cancel` closes the question; a refused pairing says why in plain words; a page left
/// with a question open answers it.
#[test]
fn bluetooth_questions_without_a_code_to_compare_are_shown_and_answered_once() {
    let found = vec![
        (
            4,
            private_bluez::device("Teclado", "input-keyboard", false, false),
        ),
        (5, private_bluez::device("Mouse", "input-mouse", false, false)),
        (6, private_bluez::device("Relógio", "", false, false)),
    ];
    let (mut koemawm, mut painel, _, seen, fake) = open_pairing("bluetooth-parear-perguntas", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Display(51));
    bluez.pairing(
        6,
        private_bluez::Pairing::Fails("org.bluez.Error.AuthenticationTimeout"),
    );
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Teclado").is_some() && page.find("button", "Parear Relógio").is_some()
    });

    // a code to type on the device: only Cancelar, until the pairing ends
    seen.click(page.find("button", "Parear Teclado").unwrap());
    koemawm.until(&mut painel, &seen, "the code, on Cancelar", |page| {
        page.says("Digite 000051 em Teclado e aperte Enter")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
            && page.find("button", "Parear").is_none()
    });
    bluez.finish_display(4);
    koemawm.until(&mut painel, &seen, "paired, the code gone", |page| {
        page.find("button", "Desconectar Teclado").is_some() && page.find("button", "Cancelar").is_none()
    });

    // a refusal by the device: in plain words
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Parear Relógio").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the device did not answer", |page| {
        page.says("O aparelho não respondeu a tempo. Tente de novo.")
    });
    assert!(
        !page.says("org.bluez") && !page.says("refused"),
        "{}",
        page.dump()
    );

    // a device that starts a pairing: Esc refuses, once
    bluez.incoming_authorization(5);
    koemawm.until(&mut painel, &seen, "asked, on Cancelar", |page| {
        page.says("Mouse quer parear com este computador")
            && page.find("button", "Cancelar").is_some_and(|b| b.focused)
    });
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(&mut painel, &seen, "refused", |page| {
        page.find("button", "Cancelar").is_none()
    });
    assert_eq!(
        bluez.answers().last().map(String::as_str),
        Some("RequestAuthorization org.bluez.Error.Rejected")
    );

    // and one that is allowed, from the keyboard
    bluez.incoming_authorization(5);
    koemawm.until(&mut painel, &seen, "asked again", |page| {
        page.find("button", "Parear").is_some() && page.says("Mouse quer parear com este computador")
    });
    koemawm.tab_until(&mut painel, &seen, &[TAB], "button", "Parear");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "allowed", |page| {
        page.find("button", "Cancelar").is_none()
    });
    assert_eq!(
        bluez.answers().last().map(String::as_str),
        Some("RequestAuthorization ok")
    );

    // BlueZ takes a question back: it goes
    bluez.incoming_authorization(5);
    koemawm.until(&mut painel, &seen, "asked a third time", |page| {
        page.find("button", "Cancelar").is_some()
    });
    bluez.tell_agent("Cancel");
    koemawm.until(&mut painel, &seen, "taken back", |page| {
        page.find("button", "Cancelar").is_none()
    });
    assert_eq!(bluez.answers().last().map(String::as_str), Some("Cancel ok"));

    // the page left with a question open: answered, once
    bluez.incoming_authorization(5);
    koemawm.until(&mut painel, &seen, "asked a fourth time", |page| {
        page.find("button", "Cancelar").is_some()
    });
    let before = bluez.answers().len();
    koemawm.go(&mut painel, &seen, "claro ou escuro");
    koemawm.until(&mut painel, &seen, "answered and all given back", |_| {
        bluez.answers().len() == before + 1 && !bluez.agent().0
    });
    assert_eq!(
        bluez.answers()[before],
        "RequestAuthorization org.bluez.Error.Rejected"
    );
    koemawm.bluetooth(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the page again, with no question", |page| {
        page.find("button", "Parear Mouse").is_some()
    });
    assert!(page.find("button", "Cancelar").is_none() && !page.says("O aparelho não respondeu"));
    assert_eq!(bluez.answers().len(), before + 1);
    assert_eq!(painel.ended, None);
}

/// In a window as narrow as the monitor the found devices and
/// the question work from the keyboard alone, with a name too long for the line.
#[test]
fn pairing_works_from_the_keyboard_in_a_narrow_window() {
    let long = "Um aparelho com um nome muito, muito, muito longo mesmo";
    let found = vec![
        (4, private_bluez::device(long, "audio-headset", false, false)),
        (5, private_bluez::device("Caixa", "audio-card", false, false)),
    ];
    let (mut koemawm, mut painel, _, seen, fake) = open_pairing("bluetooth-parear-estreita", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, private_bluez::Pairing::Confirm(654_321));
    koemawm.bluetooth(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "found", |page| {
        page.find("button", &format!("Parear {long}")).is_some()
            && page.find("button", "Parear Caixa").is_some()
    });
    koemawm.narrow(&mut painel);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    koemawm.focus_on(&mut painel, &seen, "Bluetooth");
    let pair = format!("Parear {long}");
    koemawm.tab_until(&mut painel, &seen, &[TAB], "button", &pair);
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the question, on Parear", |page| {
        page.says(&format!("Confirme que o código 654321 aparece em {long}"))
            && page.find("button", "Parear").is_some_and(|b| b.focused)
    });
    // Tab goes to Cancelar and back, and Enter on Parear pairs
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "paired", |page| {
        page.find("button", &format!("Desconectar {long}")).is_some()
    });
    assert_eq!(bluez.answers(), ["RequestConfirmation ok"]);
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "{window:?}");
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Bluetooth page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide, with the paired devices (a long
/// name, one with its battery), the question before forgetting, the radio off and the service
/// gone. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_bluetooth_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let devices = vec![
        paired("Fone do mantenedor", "audio-headset", true, 1),
        paired(
            "Um aparelho com um nome muito, muito, muito longo mesmo",
            "input-keyboard",
            false,
            2,
        ),
        paired("Mouse", "input-mouse", true, 3),
        paired("Celular", "phone", false, 4),
        paired("<b>Caixa</b> de som", "audio-card", false, 5),
    ];
    let (mut koemawm, mut painel, config, seen, fake) =
        open_bluetooth("fotos-bluetooth-pagina", Some("on"), devices);
    koemawm.bluetooth(&mut painel, &seen);
    fake.bluez.set_battery(1, Some(80));
    fake.bluez.set_battery(3, Some(15));
    koemawm.until(&mut painel, &seen, "the batteries", |page| {
        page.says("Conectado · Fone com microfone · AA:BB:CC:00:00:01 · Bateria 80%")
    });
    let shoot = |koemawm: &mut Koemawm,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.wait(painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            camera.take(
                &mut koemawm.state,
                &output,
                &format!("painel-bluetooth-{state}-{scheme}-{width}"),
            );
        }
    };
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        shoot(&mut koemawm, &mut painel, &mut camera, "lista", width);
        let page = koemawm.read(&mut painel, &seen);
        seen.click(page.find("button", "Esquecer Fone do mantenedor").unwrap());
        koemawm.until(&mut painel, &seen, "the question", |page| {
            page.says("Esquecer Fone do mantenedor?")
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "esquecer", width);
        koemawm.type_key(&mut painel, ESC);
        koemawm.until(&mut painel, &seen, "the question gone", |page| {
            !page.says("Esquecer Fone do mantenedor?")
        });
    }
    // the radio off, then the service gone: the page dimmed and saying so
    fake.bluez.set_power_state("off");
    koemawm.until(&mut painel, &seen, "off", |page| page.says("Desligado"));
    shoot(&mut koemawm, &mut painel, &mut camera, "desligado", "estreita");
    fake.bluez.service.quit();
    koemawm.until(&mut painel, &seen, "the service gone", |page| {
        page.says("O serviço de Bluetooth não está rodando")
    });
    shoot(&mut koemawm, &mut painel, &mut camera, "sem-servico", "estreita");
}

/// Not compared: pictures of the Bluetooth page's pairing in the
/// Painel's dark and light looks, in its own window and maximised on a monitor 700 px wide: the
/// devices found, a code to compare, a PIN being typed, a code to type on the device, a device that
/// asks to pair, and a refusal said in plain words. Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_bluetooth_pairing() {
    use private_bluez::{Pairing, device};
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let found = vec![
        (4, device("Celular do mantenedor", "phone", false, false)),
        (5, device("Fone antigo", "audio-headset", false, false)),
        (
            6,
            device(
                "Um aparelho com um nome muito, muito, muito longo mesmo",
                "input-keyboard",
                false,
                false,
            ),
        ),
        (7, device("Caixa de som", "audio-card", false, false)),
    ];
    let (mut koemawm, mut painel, config, seen, fake) = open_pairing("fotos-bluetooth-parear", found);
    let bluez = &fake.bluez;
    bluez.pairing(4, Pairing::Confirm(123_456));
    bluez.pairing(5, Pairing::Pin("0000"));
    bluez.pairing(6, Pairing::Display(51));
    bluez.pairing(7, Pairing::Fails("org.bluez.Error.AuthenticationFailed"));
    koemawm.bluetooth(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "found", |page| {
        page.find("button", "Parear Caixa de som").is_some()
    });
    let shoot = |koemawm: &mut Koemawm,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.wait(painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            camera.take(
                &mut koemawm.state,
                &output,
                &format!("painel-bluetooth2-{state}-{scheme}-{width}"),
            );
        }
    };
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        shoot(&mut koemawm, &mut painel, &mut camera, "perto", width);

        let page = koemawm.read(&mut painel, &seen);
        seen.click(page.find("button", "Parear Celular do mantenedor").unwrap());
        koemawm.until(&mut painel, &seen, "the code", |page| {
            page.says("Confirme que o código 123456 aparece em Celular do mantenedor")
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "confirmar", width);
        koemawm.type_key(&mut painel, ESC);
        koemawm.until(&mut painel, &seen, "refused", |page| {
            page.says("O pareamento foi cancelado.")
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "cancelado", width);

        let page = koemawm.read(&mut painel, &seen);
        seen.click(page.find("button", "Parear Fone antigo").unwrap());
        koemawm.until(&mut painel, &seen, "the PIN's field", |page| {
            text_box(page, "Digite o PIN de Fone antigo").is_some_and(|field| field.focused)
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "pin-vazio", width);
        koemawm.type_digits(&mut painel, "1234");
        koemawm.until(&mut painel, &seen, "typed", |page| {
            page.find("button", "Parear").is_some_and(|b| b.sensitive)
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "pin-digitado", width);
        koemawm.type_key(&mut painel, ESC);
        koemawm.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });

        let page = koemawm.read(&mut painel, &seen);
        seen.click(page.find("button", "Parear Caixa de som").unwrap());
        koemawm.until(&mut painel, &seen, "the failure", |page| {
            page.says("Não foi possível parear: o código não confere ou o aparelho recusou.")
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "falha", width);

        let long = "Um aparelho com um nome muito, muito, muito longo mesmo";
        // by keyboard: below what the narrow window shows
        koemawm.tab_until(&mut painel, &seen, &[TAB], "button", &format!("Parear {long}"));
        koemawm.type_key(&mut painel, ENTER);
        koemawm.until(&mut painel, &seen, "the code to type", |page| {
            page.says(&format!("Digite 000051 em {long} e aperte Enter"))
                && page.find("button", "Cancelar").is_some()
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "exibir", width);
        koemawm.type_key(&mut painel, ESC);
        koemawm.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });

        bluez.incoming_authorization(7);
        koemawm.until(&mut painel, &seen, "asked", |page| {
            page.says("Caixa de som quer parear com este computador")
        });
        shoot(&mut koemawm, &mut painel, &mut camera, "autorizar", width);
        koemawm.type_key(&mut painel, ESC);
        koemawm.until(&mut painel, &seen, "refused", |page| {
            page.find("button", "Cancelar").is_none()
        });
    }
}

/// [`open_seen`] with a private sound server in the Painel's runtime folder, with a null sink for
/// each of `sinks` and a microphone for each of `sources`; `None` when this machine cannot run one.
fn open_sound(
    name: &str,
    sinks: &[&str],
    sources: &[&str],
) -> Option<(Koemawm, Painel, Seen, private_sound::Sound, PathBuf)> {
    let mut sound = None;
    // the runtime folder is called `runtime-{name}`, and the Painel's PULSE_SERVER is the server of
    // that name
    let (koemawm, painel, config, seen) = open_seen(name, |_| {
        sound = private_sound::Sound::start_with_microphones(&format!("runtime-{name}"), sinks, sources);
    });
    Some((koemawm, painel, seen, sound?, config))
}

impl Koemawm {
    /// The Som page, chosen by the search, once its Aplicativos card is there.
    fn som(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "som");
        self.until(painel, seen, "the Som page", |page| page.says("Aplicativos"))
    }
}

/// The server's number of the one stream of sound there is.
fn stream_number(sound: &private_sound::Sound) -> String {
    let listed = sound.pactl(&["list", "short", "sink-inputs"]);
    listed.split_whitespace().next().unwrap_or_default().to_owned()
}

/// The Som page lists the outputs and the microphones of a private sound
/// server, chooses the default of each, moves the volume and the mute of the default, and shows a
/// program's row while it plays; a name with markup is plain text.
#[test]
fn the_som_page_lists_chooses_and_sets_the_volume_and_mute() {
    let Some((mut koemawm, mut painel, seen, mut sound, _)) =
        open_sound("som-pagina", &["a", "b"], &["mic", "mic2"])
    else {
        return;
    };
    sound.pactl(&["set-sink-volume", "a", "55%"]);
    sound.pactl(&["set-source-volume", "mic", "35%"]);
    sound.set_default_source("mic");
    koemawm.som(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the devices", |page| {
        ["a", "b", "mic", "mic2"]
            .iter()
            .all(|name| page.find("radio", name).is_some())
            && page.says("Nenhum aplicativo tocando som")
            && page
                .find("slider", "Volume de a")
                .is_some_and(|slider| seen.value(slider) == 55.0)
            && page
                .find("slider", "Volume de mic")
                .is_some_and(|slider| seen.value(slider) == 35.0)
    });
    assert!(
        !page.says("O servidor de som não está rodando"),
        "{}",
        page.dump()
    );

    // choosing the other output: the server's choice, which a session manager would act on
    // GTK tabs to the chosen button of a group alone: the arrow goes to the next
    koemawm.tab_to(&mut painel, &seen, "radio", "a");
    koemawm.type_key(&mut painel, DOWN);
    koemawm.focus_on(&mut painel, &seen, "b");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "b chosen", |page| {
        page.find("radio", "b").is_some_and(|radio| radio.chosen)
            && sound
                .configured("default.configured.audio.sink")
                .is_some_and(|name| name.contains("\"b\""))
    });
    koemawm.tab_to(&mut painel, &seen, "radio", "mic");
    koemawm.type_key(&mut painel, DOWN);
    koemawm.focus_on(&mut painel, &seen, "mic2");
    koemawm.type_key(&mut painel, SPACE);
    koemawm.until(&mut painel, &seen, "mic2 chosen", |page| {
        page.find("radio", "mic2").is_some_and(|radio| radio.chosen)
            && sound
                .configured("default.configured.audio.source")
                .is_some_and(|name| name.contains("\"mic2\""))
    });

    // the server's default moved with the choice: the controls are b's now
    sound.pactl(&["set-sink-volume", "b", "30%"]);
    koemawm.until(&mut painel, &seen, "b's volume", |page| {
        page.find("slider", "Volume de b")
            .is_some_and(|slider| seen.value(slider) == 30.0)
    });
    // the slider by the keyboard, once it has it
    // back from the microphone, which it is before: forward would go round through the sidebar,
    // where Tab chooses each page in turn, the last of them Energia and no longer Som
    koemawm.back_to(&mut painel, &seen, "slider", "Volume de b");
    koemawm.type_key(&mut painel, RIGHT);
    koemawm.until(&mut painel, &seen, "31% on the server", |_| {
        sound.pactl(&["get-sink-volume", "b"]).contains("31%")
    });
    // a click on the mute, and the other program's change of it shows
    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Silenciar b").unwrap());
    koemawm.until(&mut painel, &seen, "muted", |page| {
        sound.pactl(&["get-sink-mute", "b"]).contains("yes")
            && page.find("button", "Ativar o som de b").is_some()
    });
    sound.pactl(&["set-sink-mute", "b", "no"]);
    koemawm.until(&mut painel, &seen, "unmuted by the server", |page| {
        page.find("button", "Silenciar b").is_some()
    });
    sound.pactl(&["set-sink-volume", "b", "20%"]);
    koemawm.until(&mut painel, &seen, "the slider follows the server", |page| {
        page.find("slider", "Volume de b")
            .is_some_and(|slider| seen.value(slider) == 20.0)
    });
    // what the server told is no change asked: the volume is what the server set
    assert!(sound.pactl(&["get-sink-volume", "b"]).contains("20%"));

    // a program's row comes with it, with its volume and mute, and goes when it stops
    let player = sound.play("Tocador", &["application.icon_name=nao-existe-no-tema"]);
    let page = koemawm.until(&mut painel, &seen, "its row", |page| {
        page.find("slider", "Volume de Tocador").is_some() && !page.says("Nenhum aplicativo tocando som")
    });
    seen.click(page.find("button", "Silenciar Tocador").unwrap());
    koemawm.until(&mut painel, &seen, "its mute", |_| {
        sound.pactl(&["list", "sink-inputs"]).contains("Mute: yes")
    });
    koemawm.tab_to(&mut painel, &seen, "slider", "Volume de Tocador");
    koemawm.type_key(&mut painel, RIGHT);
    koemawm.until(&mut painel, &seen, "its volume", |_| {
        sound.pactl(&["list", "sink-inputs"]).contains(" 1% ")
    });
    sound.stop_player(player);
    koemawm.until(&mut painel, &seen, "its row gone", |page| {
        page.find("slider", "Volume de Tocador").is_none() && page.says("Nenhum aplicativo tocando som")
    });
    assert_eq!(painel.ended, None);
}

/// What a program says of itself is plain text on the Som page.
#[test]
fn the_som_page_shows_a_programs_name_as_plain_text() {
    let Some((mut koemawm, mut painel, seen, mut sound, _)) = open_sound("som-texto", &["a"], &[]) else {
        return;
    };
    koemawm.som(&mut painel, &seen);
    sound.play("<b>Negrito</b>", &[]);
    let page = koemawm.until(&mut painel, &seen, "its row", |page| page.says("<b>Negrito</b>"));
    assert!(
        page.find("slider", "Volume de <b>Negrito</b>").is_some(),
        "{}",
        page.dump()
    );
    // no microphone: the card says so
    assert!(page.says("Nenhum microfone"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// With no sound server running, the page says so and has no control.
#[test]
fn the_som_page_without_a_sound_server_says_so() {
    let (mut koemawm, mut painel, _, seen) = open_seen("som-sem-servidor", |_| {});
    koemawm.go(&mut painel, &seen, "som");
    let page = koemawm.until(&mut painel, &seen, "the page saying so", |page| {
        page.says("O servidor de som não está rodando")
    });
    assert!(page.all("slider").is_empty(), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Som page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide: two outputs and two
/// microphones, programs with a long name and with markup, and no sound server. Run with the
/// folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_som_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let Some((mut koemawm, mut painel, seen, mut sound, config)) =
        open_sound("fotos-som-pagina", &["a", "b"], &["mic", "mic2"])
    else {
        return;
    };
    sound.pactl(&["set-sink-volume", "a", "70%"]);
    sound.pactl(&["set-source-volume", "mic", "35%"]);
    sound.set_default_source("mic");
    let shoot = |koemawm: &mut Koemawm,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.wait(painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            camera.take(
                &mut koemawm.state,
                &output,
                &format!("painel-som-{state}-{scheme}-{width}"),
            );
        }
    };
    koemawm.som(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the devices", |page| {
        page.find("radio", "mic2").is_some()
    });
    shoot(&mut koemawm, &mut painel, &mut camera, "vazia", "larga");
    sound.play("Firefox", &["application.icon_name=firefox"]);
    sound.play(
        "<b>Negrito</b> com um nome muito, muito, muito comprido mesmo",
        &[],
    );
    sound.play("Sem Icone", &[]);
    koemawm.until(&mut painel, &seen, "the rows", |page| {
        page.find("slider", "Volume de Firefox").is_some()
            && page.find("slider", "Volume de Sem Icone").is_some()
    });
    let number = stream_number(&sound);
    sound.pactl(&["set-sink-input-volume", &number, "60%"]);
    sound.pactl(&["set-sink-input-mute", &number, "yes"]);
    koemawm.until(&mut painel, &seen, "the first muted", |page| {
        page.find("button", "Ativar o som de Firefox").is_some()
    });
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        shoot(&mut koemawm, &mut painel, &mut camera, "tocando", width);
    }
    drop(sound);
    koemawm.until(&mut painel, &seen, "the server gone", |page| {
        page.says("O servidor de som não está rodando")
    });
    shoot(&mut koemawm, &mut painel, &mut camera, "sem-servidor", "estreita");
}

/// What the fake UPower of a test says.
enum Upowers {
    /// Not on the bus.
    Absent,
    /// On the bus, with no battery: a desktop.
    NoBattery,
    With(private_power::Battery),
}

/// A fake UPower and a fake power-profiles-daemon on the Painel's system bus, all gone with the
/// test.
struct FakeEnergy {
    upower: Option<private_power::Upower>,
    ppd: Option<private_power::Ppd>,
    // last: the bus outlives the services on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder, the `upower` and the
/// daemon (`profiles` listed, the second the one in force) on it, before the Painel starts.
fn open_energy(
    name: &str,
    upower: Upowers,
    daemon: Option<(&[&str], &str)>,
) -> (Koemawm, Painel, PathBuf, Seen, FakeEnergy) {
    let mut fake = None;
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let upower = match upower {
            Upowers::Absent => None,
            Upowers::NoBattery => Some(private_power::Upower::start(&bus.address, None)),
            Upowers::With(battery) => Some(private_power::Upower::start(&bus.address, Some(battery))),
        };
        let ppd = daemon.map(|(profiles, active)| {
            private_power::Ppd::start(&bus.address, private_power::Daemon::Upower, profiles, active)
        });
        fake = Some(FakeEnergy {
            upower,
            ppd,
            _bus: bus,
        });
    });
    (koemawm, painel, config, seen, fake.unwrap())
}

fn on_battery(state: u32, percentage: f64, time_to_empty: i64, time_to_full: i64) -> Upowers {
    Upowers::With(private_power::Battery {
        kind: 2,
        state,
        percentage,
        time_to_empty,
        time_to_full,
    })
}

const ALL_PLANS: &[&str] = &["power-saver", "balanced", "performance"];

impl Koemawm {
    /// The Energia page, chosen by the search, once its Plano de energia card is there.
    fn energia(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "energia");
        self.until(painel, seen, "the Energia page", |page| {
            page.says("Plano de energia")
        })
    }
}

/// Whether the page says a plan was refused: the service's own words follow, which are no concern here.
fn refused(page: &seen::Screen) -> bool {
    (page.names("label").iter()).any(|label| label.starts_with("Não foi possível mudar o plano de energia."))
}

/// The Energia page against a fake UPower and a fake power-profiles-daemon:
/// the battery in a line that follows UPower, the plans the daemon lists with the one in force
/// chosen, a click that reaches the daemon (allowing the password prompt), the reason of a reduced
/// performance, a refusal in plain words that leaves the plan as it was, and another program's
/// change followed.
#[test]
fn the_energia_page_shows_the_battery_and_the_plans_and_a_click_changes_the_plan() {
    let (mut koemawm, mut painel, _, seen, fake) = open_energy(
        "energia-pagina",
        on_battery(1, 73.0, 0, 4800),
        Some((ALL_PLANS, "balanced")),
    );
    let (upower, ppd) = (fake.upower.as_ref().unwrap(), fake.ppd.as_ref().unwrap());
    koemawm.energia(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the battery and the plans", |page| {
        page.says("73% · carregando · 1 h 20 min para encher")
            && page
                .find("toggle button", "Equilibrado")
                .is_some_and(|b| b.chosen)
    });
    assert!(page.says("Sistema"), "the group of the page");
    for plan in ["Economia", "Desempenho"] {
        let button = page
            .find("toggle button", plan)
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(button.sensitive && !button.chosen, "{}", page.dump());
    }
    // the two times, the second because there is a battery
    assert_eq!(page.all("combo box").len(), 2, "{}", page.dump());
    assert!(page.says("Suspender na bateria depois de"), "{}", page.dump());

    upower.show(Some(private_power::Battery {
        kind: 2,
        state: 2,
        percentage: 40.0,
        time_to_empty: 11_100,
        time_to_full: 0,
    }));
    koemawm.until(&mut painel, &seen, "discharging", |page| {
        page.says("40% · descarregando · 3 h 5 min restantes")
    });

    // a click: the daemon is asked, allowing the interactive authorization
    seen.click(page.find("toggle button", "Desempenho").unwrap());
    koemawm.until(&mut painel, &seen, "performance in force", |page| {
        ppd.active() == "performance" && page.find("toggle button", "Desempenho").is_some_and(|b| b.chosen)
    });
    assert_eq!(ppd.asked_interactively(), [true]);

    // the reason of a reduced performance, in words
    ppd.set_degraded("high-operating-temperature");
    koemawm.until(&mut painel, &seen, "the reason", |page| {
        page.says("Desempenho reduzido: a temperatura está alta.")
    });
    // another program changes the plan: followed, and no click of ours
    ppd.set_active("power-saver");
    let page = koemawm.until(&mut painel, &seen, "the other program's plan", |page| {
        page.find("toggle button", "Economia").is_some_and(|b| b.chosen)
    });
    assert_eq!(ppd.asked_interactively().len(), 1);

    // a refusal says so, and the plan is the one the daemon has
    ppd.script.lock().unwrap().refused = true;
    seen.click(page.find("toggle button", "Equilibrado").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the refusal", |page| {
        refused(page) && page.find("toggle button", "Economia").is_some_and(|b| b.chosen)
    });
    assert!(
        !page.find("toggle button", "Equilibrado").unwrap().chosen,
        "{}",
        page.dump()
    );
    assert_eq!(ppd.active(), "power-saver");
    assert_eq!(painel.ended, None);
}

/// Only the plans the daemon lists are offered.
#[test]
fn the_energia_page_offers_only_the_plans_the_daemon_lists() {
    let (mut koemawm, mut painel, _, seen, _fake) = open_energy(
        "energia-dois-planos",
        Upowers::NoBattery,
        Some((&["balanced", "power-saver"], "power-saver")),
    );
    koemawm.energia(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the plans", |page| {
        page.find("toggle button", "Economia").is_some_and(|b| b.chosen)
    });
    assert!(page.find("toggle button", "Equilibrado").is_some());
    assert!(
        page.find("toggle button", "Desempenho").is_none(),
        "{}",
        page.dump()
    );
}

/// A machine without a battery (UPower says there is none, or is not there)
/// has no Bateria card and no time to suspend, only the first of the two times.
#[test]
fn the_energia_page_without_a_battery_has_no_battery_and_no_time_to_suspend() {
    for (name, upower) in [
        ("energia-sem-bateria", Upowers::NoBattery),
        ("energia-sem-upower", Upowers::Absent),
    ] {
        let (mut koemawm, mut painel, _, seen, _fake) =
            open_energy(name, upower, Some((ALL_PLANS, "balanced")));
        koemawm.energia(&mut painel, &seen);
        let page = koemawm.until(&mut painel, &seen, "the plans", |page| {
            page.find("toggle button", "Equilibrado")
                .is_some_and(|b| b.chosen)
        });
        assert!(page.says("Bloquear e apagar a tela depois de"), "{}", page.dump());
        assert_eq!(page.all("combo box").len(), 1, "{}", page.dump());
        assert!(!page.says("Suspender na bateria depois de"), "{}", page.dump());
        assert!(
            !page.says("Bateria cheia") && !page.says("carregando"),
            "{}",
            page.dump()
        );
    }
}

/// Without the daemon the plan card is dimmed and says why; the times, which
/// are the file's, stay free.
#[test]
fn the_energia_page_without_the_daemon_dims_the_plans_and_says_why() {
    let (mut koemawm, mut painel, _, seen, _fake) =
        open_energy("energia-sem-servico", on_battery(1, 50.0, 0, 3600), None);
    koemawm.energia(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de planos de energia não está instalado ou não está rodando.")
    });
    for plan in ["Economia", "Equilibrado", "Desempenho"] {
        let button = page
            .find("toggle button", plan)
            .unwrap_or_else(|| panic!("{plan}"));
        assert!(!button.sensitive && !button.chosen, "{}", page.dump());
    }
    assert!(
        page.all("combo box").iter().all(|combo| combo.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// A time chosen on the page is written to `koemawm.toml` as any option is,
/// with the keyboard: "Nunca" is 0.
#[test]
fn the_energia_times_are_written_to_koemawm_toml() {
    let (mut koemawm, mut painel, config, seen, _fake) = open_energy(
        "energia-tempos",
        on_battery(2, 80.0, 7200, 0),
        Some((ALL_PLANS, "balanced")),
    );
    let file = config.join("koemawm.toml");
    koemawm.energia(&mut painel, &seen);
    // an open list starts before its first row, so the fifth arrow is the fifth choice: 10 min
    koemawm.go(&mut painel, &seen, "bloquear e apagar a tela");
    let text = koemawm.press(
        &mut painel,
        &[&[SPACE], &[DOWN], &[DOWN], &[DOWN], &[DOWN], &[DOWN]],
        &[ENTER],
        &file,
    );
    assert!(text.contains("lock_after = 600"), "{text}");
    // the first row of the suspension's list is Nunca: 0
    koemawm.go(&mut painel, &seen, "suspender na bateria");
    let text = koemawm.press(&mut painel, &[&[SPACE], &[DOWN]], &[ENTER], &file);
    assert!(text.contains("suspend_on_battery_after = 0"), "{text}");
    let page = koemawm.until(&mut painel, &seen, "Nunca shown", |page| {
        page.all("combo box").iter().any(|combo| combo.name == "Nunca")
    });
    assert!(
        page.all("combo box").iter().any(|combo| combo.name == "10 min"),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the Energia page in the Painel's dark and light
/// looks, in its own window and maximised on a monitor 700 px wide: with a battery (charging, then
/// discharging with the performance reduced, then a refusal), without a battery, without the
/// daemon, and Run with the folder for the PNGs in
/// `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_energia_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let cases = [
        (
            "com-bateria",
            on_battery(1, 73.0, 0, 4800),
            Some((ALL_PLANS, "balanced")),
        ),
        (
            "sem-bateria",
            Upowers::NoBattery,
            Some((ALL_PLANS, "performance")),
        ),
        ("sem-servico", on_battery(2, 15.0, 1500, 0), None),
    ];
    for (case, upower, daemon) in cases {
        let (mut koemawm, mut painel, config, seen, fake) =
            open_energy(&format!("fotos-energia-{case}"), upower, daemon);
        koemawm.energia(&mut painel, &seen);
        koemawm.until(&mut painel, &seen, "the page", |page| {
            page.find("toggle button", "Equilibrado")
                .is_some_and(|b| b.sensitive)
                || page.says("O serviço de planos de energia não está instalado ou não está rodando.")
        });
        let shoot = |koemawm: &mut Koemawm, painel: &mut Painel, camera: &mut camera::Camera, state: &str| {
            for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
                std::fs::write(config.join("appearance.toml"), look).unwrap();
                koemawm.wait(painel, Duration::from_secs(1));
                let output = koemawm.outputs[0].clone();
                camera.take(
                    &mut koemawm.state,
                    &output,
                    &format!("painel-energia-{case}-{state}-{scheme}"),
                );
            }
        };
        shoot(&mut koemawm, &mut painel, &mut camera, "larga");
        if let Some(ppd) = &fake.ppd {
            // discharging, the performance reduced, and a plan refused
            if let Some(upower) = &fake.upower {
                upower.show(Some(private_power::Battery {
                    kind: 2,
                    state: 2,
                    percentage: 15.0,
                    time_to_empty: 1500,
                    time_to_full: 0,
                }));
            }
            ppd.set_degraded("lap-detected");
            koemawm.until(&mut painel, &seen, "the reason", |page| {
                page.says("Desempenho reduzido: o computador está no colo.")
            });
            ppd.script.lock().unwrap().refused = true;
            let page = koemawm.read(&mut painel, &seen);
            seen.click(page.find("toggle button", "Economia").unwrap());
            koemawm.until(&mut painel, &seen, "the refusal", refused);
            koemawm.narrow(&mut painel);
            shoot(&mut koemawm, &mut painel, &mut camera, "estreita");
        } else {
            koemawm.narrow(&mut painel);
            shoot(&mut koemawm, &mut painel, &mut camera, "estreita");
        }
    }
}

/// A fake AccountsService on the Painel's system bus, all gone with the test.
struct FakeAccounts {
    accounts: Option<private_accounts::Accounts>,
    /// Where the fake keeps the photo it was given.
    icons: PathBuf,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// The uid the Painel runs as, which is the account the page asks for.
fn own_uid() -> u32 {
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").unwrap())
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and, if `service`,
/// the fake AccountsService on it with the own user, Maria Souza, "maria", a common user.
fn open_accounts(name: &str, service: bool) -> (Koemawm, Painel, PathBuf, Seen, FakeAccounts) {
    let mut fake = None;
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = service.then(|| {
            private_accounts::Accounts::start(&bus.address, own_uid(), "maria", "Maria Souza", false, &icons)
        });
        fake = Some(FakeAccounts {
            accounts,
            icons,
            _bus: bus,
        });
    });
    (koemawm, painel, config, seen, fake.unwrap())
}

impl Koemawm {
    /// The Usuários page, chosen by the search, once its two cards are there.
    fn usuarios(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "usuarios");
        self.until(painel, seen, "the Usuários page", |page| {
            page.says("Sua conta") && page.says("Senha")
        })
    }
}

/// The Usuários page shows the own account as AccountsService has it; a name
/// typed and saved with Enter reaches the service (cleaned, allowing the password prompt), the
/// name another program gives, and the type, are followed, and a refusal is said in plain words.
#[test]
fn the_usuarios_page_shows_the_account_and_a_new_name_reaches_the_service() {
    let (mut koemawm, mut painel, _, seen, fake) = open_accounts("usuarios-conta", true);
    let accounts = fake.accounts.as_ref().unwrap();
    koemawm.usuarios(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the account", |page| {
        page.says("maria")
            && text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "Maria Souza")
    });
    assert!(page.says("Sistema"), "the group of the page");
    assert!(
        page.says("Nome de login") && page.says("Tipo de conta") && page.says("Comum"),
        "{}",
        page.dump()
    );
    assert!(
        text_box(&page, "Nome").unwrap().sensitive && page.find("button", "Foto").unwrap().sensitive,
        "{}",
        page.dump()
    );

    // the name: selected and replaced, saved by Enter
    koemawm.tab_to(&mut painel, &seen, "text box", "Nome");
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "ana lima");
    koemawm.until(&mut painel, &seen, "typed", |page| {
        text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "ana lima")
    });
    assert_eq!(accounts.real_name(), "Maria Souza", "nothing sent before Enter");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the name kept", |_| {
        accounts.real_name() == "ana lima"
    });
    assert_eq!(accounts.script.lock().unwrap().interactive, [true]);

    // the name and the type another program gives, which the entry was not edited since
    accounts.rename_elsewhere("Maria Silva");
    accounts.promote_elsewhere(true);
    koemawm.until(&mut painel, &seen, "the other program's changes", |page| {
        page.says("Administrador")
            && text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "Maria Silva")
    });
    assert_eq!(
        accounts.script.lock().unwrap().names,
        ["ana lima"],
        "no change of ours"
    );

    // a refusal says so, and the name is the one the service has
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "outra");
    koemawm.until(&mut painel, &seen, "typed", |page| {
        text_box(page, "Nome").is_some_and(|name| seen_text(&seen, &name) == "outra")
    });
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert_eq!(accounts.real_name(), "Maria Silva");
    assert_eq!(painel.ended, None);
}

/// The text of a text box as a screen reader reads it.
fn seen_text(seen: &Seen, node: &seen::Node) -> String {
    seen.text(node)
}

/// Without AccountsService the account card is dimmed and says so, its name and
/// photo cannot be touched; the password does not need it and stays free.
#[test]
fn the_usuarios_page_without_the_service_dims_the_account_and_says_so() {
    let (mut koemawm, mut painel, _, seen, _fake) = open_accounts("usuarios-sem-servico", false);
    koemawm.usuarios(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de contas de usuários não está instalado ou não está rodando.")
    });
    assert!(!text_box(&page, "Nome").unwrap().sensitive, "{}", page.dump());
    assert!(!page.find("button", "Foto").unwrap().sensitive, "{}", page.dump());
    assert!(
        page.find("button", "Trocar a senha").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// Opens the password form of the Usuários page and gives the keyboard to its first entry.
fn open_password_form(koemawm: &mut Koemawm, painel: &mut Painel, seen: &Seen) {
    let page = koemawm.until(painel, seen, "the button of the password", |page| {
        page.find("button", "Trocar a senha")
            .is_some_and(|button| button.sensitive)
    });
    seen.click(page.find("button", "Trocar a senha").unwrap());
    koemawm.until(painel, seen, "the keyboard on the current password", |page| {
        text_box(page, "Senha atual").is_some_and(|entry| entry.focused && seen.text(&entry).is_empty())
    });
}

/// Types `word` in the entry named `name`, once the keyboard is there, and waits until it shows.
fn type_secret(koemawm: &mut Koemawm, painel: &mut Painel, seen: &Seen, name: &str, word: &str) {
    koemawm.until(painel, seen, &format!("the keyboard on {name}"), |page| {
        text_box(page, name).is_some_and(|entry| entry.focused)
    });
    koemawm.type_text(painel, word);
    koemawm.until(painel, seen, "typed, hidden", |page| {
        text_box(page, name).is_some_and(|entry| seen.text(&entry).chars().count() == word.chars().count())
    });
}

/// The password form asks the current, the new and its confirmation, Trocar
/// waits until the two new ones agree, a wrong current password is said and the form stays, the right
/// one changes it in the fake `passwd`, with exactly what was typed; the passwords are never in the
/// tree, the descriptions or the log, and the entries are empty after each try.
#[test]
fn the_password_form_changes_the_password_through_passwd_and_never_shows_it() {
    let (mut koemawm, mut painel, config, seen, _fake) = open_accounts("usuarios-senha", true);
    let program = config.parent().unwrap().parent().unwrap().join("passwd");
    koemawm.usuarios(&mut painel, &seen);
    let never_said = |koemawm: &mut Koemawm, painel: &mut Painel, words: &[&str]| {
        for word in words {
            never_said_of(koemawm, painel, &seen, &config, word);
        }
    };
    open_password_form(&mut koemawm, &mut painel, &seen);
    let change_is = |page: &seen::Screen| page.find("button", "Trocar").map(|button| button.sensitive);
    assert_eq!(
        change_is(&koemawm.read(&mut painel, &seen)),
        Some(false),
        "nothing typed yet"
    );

    // a wrong current password: said, the form stays, the entries are empty
    type_secret(&mut koemawm, &mut painel, &seen, "Senha atual", "errada");
    never_said(&mut koemawm, &mut painel, &["errada"]);
    koemawm.type_key(&mut painel, ENTER);
    type_secret(&mut koemawm, &mut painel, &seen, "Nova senha", "novasenhaboa");
    koemawm.type_key(&mut painel, ENTER);
    type_secret(
        &mut koemawm,
        &mut painel,
        &seen,
        "Repetir a nova senha",
        "novasenhaboa",
    );
    let page = koemawm.until(&mut painel, &seen, "Trocar free", |page| {
        change_is(page) == Some(true)
    });
    never_said(&mut koemawm, &mut painel, &["errada", "novasenhaboa"]);
    seen.click(page.find("button", "Trocar").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the current password was wrong", |page| {
        page.says("A senha atual não está certa.")
            && text_box(page, "Senha atual").is_some_and(|entry| entry.focused)
    });
    for name in ["Senha atual", "Nova senha", "Repetir a nova senha"] {
        assert_eq!(seen.text(&text_box(&page, name).unwrap()), "", "{name} emptied");
    }
    assert_eq!(change_is(&page), Some(false));
    assert_eq!(fake_passwd::changed_to(&program), None);
    never_said(&mut koemawm, &mut painel, &["errada", "novasenhaboa"]);

    // two new ones that differ: Trocar waits, and nothing runs
    let _ = std::fs::remove_file(format!("{}.pid", program.display()));
    type_secret(&mut koemawm, &mut painel, &seen, "Senha atual", "atualcerta");
    koemawm.type_key(&mut painel, ENTER);
    type_secret(&mut koemawm, &mut painel, &seen, "Nova senha", "novasenhaboa");
    koemawm.type_key(&mut painel, ENTER);
    type_secret(
        &mut koemawm,
        &mut painel,
        &seen,
        "Repetir a nova senha",
        "outrasenhaboa",
    );
    koemawm.type_key(&mut painel, ENTER);
    let page = koemawm.read(&mut painel, &seen);
    assert_eq!(change_is(&page), Some(false), "{}", page.dump());
    assert!(
        !program.with_file_name("passwd.pid").exists(),
        "Enter sent nothing to passwd"
    );
    // the same ones: free; Backspace over the difference and the right letters
    for _ in 0.."outrasenhaboa".len() {
        koemawm.type_key(&mut painel, BACKSPACE);
    }
    koemawm.until(&mut painel, &seen, "emptied", |page| {
        text_box(page, "Repetir a nova senha").is_some_and(|entry| seen.text(&entry).is_empty())
    });
    koemawm.type_text(&mut painel, "novasenhaboa");
    koemawm.until(&mut painel, &seen, "Trocar free", |page| {
        change_is(page) == Some(true)
    });
    never_said(
        &mut koemawm,
        &mut painel,
        &["atualcerta", "novasenhaboa", "outrasenhaboa"],
    );

    // Enter on the confirmation changes it: said, the form gone, exactly what was typed
    koemawm.type_key(&mut painel, ENTER);
    let page = koemawm.until(&mut painel, &seen, "the password changed", |page| {
        page.says("A senha foi trocada.") && text_box(page, "Nova senha").is_none()
    });
    assert!(
        page.find("button", "Trocar a senha")
            .is_some_and(|button| button.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(fake_passwd::changed_to(&program).as_deref(), Some("novasenhaboa"));
    never_said(
        &mut koemawm,
        &mut painel,
        &["atualcerta", "novasenhaboa", "outrasenhaboa", "errada"],
    );
    assert_eq!(painel.ended, None);
}

/// Esc closes the form and empties what was typed in it.
#[test]
fn escape_closes_the_password_form_and_forgets_what_was_typed() {
    let (mut koemawm, mut painel, _, seen, _fake) = open_accounts("usuarios-senha-esc", true);
    koemawm.usuarios(&mut painel, &seen);
    open_password_form(&mut koemawm, &mut painel, &seen);
    type_secret(&mut koemawm, &mut painel, &seen, "Senha atual", "segredo");
    koemawm.type_key(&mut painel, ESC);
    koemawm.until(
        &mut painel,
        &seen,
        "the form gone, the keyboard on its button",
        |page| {
            text_box(page, "Senha atual").is_none()
                && page
                    .find("button", "Trocar a senha")
                    .is_some_and(|button| button.focused)
        },
    );
    open_password_form(&mut koemawm, &mut painel, &seen);
    assert_eq!(painel.ended, None);
}

/// Pictures of the Usuários page, in both Temas: the account and the password form open, then
/// the account card dimmed. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_usuarios_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen, fake) = open_accounts("fotos-usuarios", true);
    // a photo, as the service keeps it: a gradient of the shell's own tests' kind
    let photo = fake.icons.join("foto.png");
    {
        let mut encoder = png::Encoder::new(std::fs::File::create(&photo).unwrap(), 256, 256);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = (0..256u32)
            .flat_map(|y| (0..256u32).flat_map(move |x| [x as u8, y as u8, 160]))
            .collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    let shoot = |koemawm: &mut Koemawm,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.wait(painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            camera.take(
                &mut koemawm.state,
                &output,
                &format!("painel-usuarios-{state}-{scheme}-{width}"),
            );
        }
    };
    koemawm.usuarios(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the account", |page| page.says("maria"));
    shoot(&mut koemawm, &mut painel, &mut camera, "sem-foto", "larga");
    fake.accounts.as_ref().unwrap().set_photo(&photo);
    koemawm.until(&mut painel, &seen, "the photo", |_| {
        !fake.accounts.as_ref().unwrap().icon_file().is_empty()
    });
    koemawm.wait(&mut painel, Duration::from_millis(500));
    open_password_form(&mut koemawm, &mut painel, &seen);
    type_secret(&mut koemawm, &mut painel, &seen, "Senha atual", "errada");
    koemawm.type_key(&mut painel, ENTER);
    type_secret(&mut koemawm, &mut painel, &seen, "Nova senha", "novasenhaboa");
    koemawm.type_key(&mut painel, ENTER);
    type_secret(
        &mut koemawm,
        &mut painel,
        &seen,
        "Repetir a nova senha",
        "novasenhaboa",
    );
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the current password was wrong", |page| {
        page.says("A senha atual não está certa.")
    });
    for width in ["larga", "estreita"] {
        if width == "estreita" {
            koemawm.narrow(&mut painel);
        }
        shoot(&mut koemawm, &mut painel, &mut camera, "formulario", width);
    }
}

/// The same page without the service, dimmed.
#[test]
#[ignore]
fn pictures_of_the_usuarios_page_without_the_service() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen, _fake) = open_accounts("fotos-usuarios-sem-servico", false);
    koemawm.usuarios(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de contas de usuários não está instalado ou não está rodando.")
    });
    for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
        std::fs::write(config.join("appearance.toml"), look).unwrap();
        koemawm.wait(&mut painel, Duration::from_secs(1));
        let output = koemawm.outputs[0].clone();
        camera.take(
            &mut koemawm.state,
            &output,
            &format!("painel-usuarios-sem-servico-{scheme}-larga"),
        );
    }
}

/// A fake PackageKit on the Painel's system bus, all gone with the test.
struct FakeUpdates {
    packagekit: Option<private_packagekit::Packagekit>,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and, if `updates`,
/// the fake PackageKit on it listing them.
fn open_updates(
    name: &str,
    updates: Option<Vec<private_packagekit::Package>>,
) -> (Koemawm, Painel, PathBuf, Seen, FakeUpdates) {
    let mut fake = None;
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let packagekit = updates.map(|updates| private_packagekit::Packagekit::start(&bus.address, updates));
        fake = Some(FakeUpdates {
            packagekit,
            _bus: bus,
        });
    });
    (koemawm, painel, config, seen, fake.unwrap())
}

/// The updates the fake lists in most of the tests below: 120 MB and 1,5 kB.
fn two_updates() -> Vec<private_packagekit::Package> {
    vec![
        private_packagekit::Package::new("linux", "6.2.1-1", Some(120_000_000)),
        private_packagekit::Package::new("koema-a", "2.0-1", Some(1_500)),
    ]
}

impl Koemawm {
    /// The Atualizações page, chosen by the search, once its card is there.
    fn atualizacoes(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "atualizacoes");
        self.until(painel, seen, "the Atualizações page", |page| {
            page.says("Atualizações do sistema")
        })
    }
}

/// The Sobre page shows what the files of the test's own root say (never the
/// machine's), "desconhecido" for what is not there, and "Copiar tudo" puts it all as text on the
/// clipboard of the Painel's display (the nested compositor's), where the search box pastes it.
#[test]
fn the_sobre_page_shows_the_computer_and_copies_it_all() {
    let (mut koemawm, mut painel, _, seen) = open_seen("sobre", |runtime_dir| {
        let root = runtime_dir.join("sobre");
        std::fs::create_dir_all(root.join("etc")).unwrap();
        std::fs::create_dir_all(root.join("proc")).unwrap();
        std::fs::write(root.join("etc/os-release"), "PRETTY_NAME=\"KoemaOS Teste\"\n").unwrap();
        std::fs::write(root.join("etc/hostname"), "maquina-de-teste\n").unwrap();
        std::fs::write(
            root.join("proc/cpuinfo"),
            "processor\t: 0\nmodel name\t: Chip Teste 3000\n",
        )
        .unwrap();
    });
    koemawm.go(&mut painel, &seen, "sobre");
    let page = koemawm.until(&mut painel, &seen, "the Sobre page", |page| {
        page.says("Este computador") && page.says("Chip Teste 3000")
    });
    assert!(page.says("KoemaOS Teste") && page.says("maquina-de-teste"));
    // no memory, no graphics card and no kernel in the root
    assert!(page.says("desconhecido"));
    seen.click(page.find("button", "Copiar tudo").unwrap());
    koemawm.search_box_pastes(&mut painel, &seen);
    let search = seen
        .screen()
        .find("search box", SEARCH)
        .map(|node| seen.text(node))
        .unwrap();
    assert!(search.starts_with("Sistema: KoemaOS Teste"), "{search:?}");
    assert_eq!(painel.ended, None);
}

/// The Aplicativos padrão page offers the apps that declare the type, shows the
/// system's default, and a choice reaches the user's `mimeapps.list` (the test's own, under its
/// private `XDG_CONFIG_HOME`; the apps and the system's defaults are in its private `share`),
/// keeping the lines that were there.
#[test]
fn the_aplicativos_page_shows_the_default_and_a_choice_reaches_the_file() {
    let (mut koemawm, mut painel, config, seen) = open_seen("aplicativos", |runtime_dir| {
        let applications = runtime_dir.join("share/applications");
        std::fs::create_dir_all(&applications).unwrap();
        for (id, name) in [("alfa", "Navegador Alfa"), ("beta", "Navegador Beta")] {
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=true\n\
                 MimeType=x-scheme-handler/https;x-scheme-handler/http;\n"
            );
            std::fs::write(applications.join(format!("koema-test-{id}.desktop")), entry).unwrap();
        }
        std::fs::write(
            applications.join("mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/https=koema-test-alfa.desktop;\n",
        )
        .unwrap();
        std::fs::create_dir_all(runtime_dir.join("config")).unwrap();
        std::fs::write(
            runtime_dir.join("config/mimeapps.list"),
            "[Added Associations]\ntext/plain=editor.desktop;\n",
        )
        .unwrap();
    });
    let list = config.parent().unwrap().join("mimeapps.list");
    koemawm.go(&mut painel, &seen, "aplicativos padrao");
    let page = koemawm.until(&mut painel, &seen, "the Aplicativos padrão page", |page| {
        page.says("Navegador Alfa") && page.says("Nenhum aplicativo instalado serve para isso")
    });
    // the kinds are all named
    for kind in ["E-mail", "Imagens", "Vídeo", "Música", "PDF", "Terminal"] {
        assert!(page.says(kind), "{kind}: {}", page.dump());
    }
    koemawm.choose(
        &mut painel,
        &seen,
        0,
        &["Navegador Alfa", "Navegador Beta"],
        "Navegador Beta",
    );
    koemawm.until(&mut painel, &seen, "the choice in the file", |_| {
        std::fs::read_to_string(&list).is_ok_and(|text| {
            text.lines()
                .any(|line| line == "x-scheme-handler/https=koema-test-beta.desktop;")
        })
    });
    let text = std::fs::read_to_string(&list).unwrap();
    assert!(
        text.contains("[Added Associations]\ntext/plain=editor.desktop;"),
        "{text}"
    );
    assert!(text.contains("text/html=koema-test-beta.desktop;"), "{text}");
    assert_eq!(painel.ended, None);
}

impl Koemawm {
    /// Ctrl+V in the search box, once it has the keyboard.
    fn search_box_pastes(&mut self, painel: &mut Painel, seen: &Seen) {
        // the click has landed once the button has the keyboard
        self.focus_on(painel, seen, "Copiar tudo");
        self.chord(painel, &[CTRL, F]);
        self.focus_on(painel, seen, SEARCH);
        self.chord(painel, &[CTRL, 47]);
        self.until(painel, seen, "the pasted text", |page| {
            page.find("search box", SEARCH)
                .is_some_and(|node| seen.text(node).starts_with("Sistema"))
        });
    }
}

/// The Atualizações page lists the updates PackageKit has (name, version, size,
/// and how many and how big in all), "Atualizar tudo" sends every id to it, the progress shows what
/// is happening and where, both buttons wait, and the result is said, with a restart asked for.
#[test]
fn the_atualizacoes_page_lists_the_updates_and_updates_everything() {
    let (mut koemawm, mut painel, _, seen, fake) = open_updates("atualizacoes-tudo", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    pk.script.lock().unwrap().restart = Some(4);
    koemawm.atualizacoes(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the list", |page| {
        page.says("2 atualizações · 120 MB") && page.says("koema-a")
    });
    assert!(page.says("Sistema"), "the group of the page");
    for text in ["linux", "6.2.1-1", "2.0-1", "120 MB", "1,5 kB"] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // to look at: no checkbox, no choosing
    assert!(page.all("check box").is_empty(), "{}", page.dump());
    for button in ["Procurar agora", "Atualizar tudo"] {
        assert!(
            page.find("button", button).is_some_and(|b| b.sensitive),
            "{button}: {}",
            page.dump()
        );
    }
    assert!(!page.says("O sistema foi atualizado."));

    seen.click(page.find("button", "Atualizar tudo").unwrap());
    let page = koemawm.until(&mut painel, &seen, "running", |page| {
        page.find("button", "Atualizar tudo")
            .is_some_and(|b| !b.sensitive)
    });
    assert!(
        !page.find("button", "Procurar agora").unwrap().sensitive,
        "{}",
        page.dump()
    );
    koemawm.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    let asked = pk.asked_of("UpdatePackages");
    assert_eq!(
        asked[0].ids,
        ["linux;6.2.1-1;x86_64;extra", "koema-a;2.0-1;x86_64;extra"],
        "every id of the list"
    );
    assert_eq!((asked[0].flags, asked[0].interactive), (1 << 1, true));

    pk.progress(8, 40, "linux;6.2.1-1;x86_64;extra");
    let page = koemawm.until(&mut painel, &seen, "downloading", |page| {
        page.says("Baixando · linux")
            && page
                .find("progress bar", "Andamento")
                .is_some_and(|bar| seen.value(bar) > 0.39 && seen.value(bar) < 0.41)
    });
    assert!(
        !page.find("button", "Atualizar tudo").unwrap().sensitive,
        "{}",
        page.dump()
    );
    pk.progress(9, 90, "koema-a;2.0-1;x86_64;extra");
    koemawm.until(&mut painel, &seen, "installing", |page| {
        page.says("Instalando · koema-a")
    });

    pk.finish();
    let page = koemawm.until(&mut painel, &seen, "the result", |page| {
        page.says("O sistema foi atualizado. Reinicie o computador para terminar.")
            && page.says("O sistema está atualizado")
    });
    // nothing left: no list, no button, no bar; the search is free again
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(page.find("button", "Procurar agora").is_some_and(|b| b.sensitive));
    assert!(!page.says("linux") && page.find("progress bar", "Andamento").is_none());
    assert_eq!(painel.ended, None);
}

/// A failed update says why in plain words, and the list stays for another try.
#[test]
fn the_atualizacoes_page_says_a_failure_in_plain_words() {
    let (mut koemawm, mut painel, _, seen, fake) = open_updates("atualizacoes-falha", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    koemawm.atualizacoes(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the list", |page| page.says("koema-a"));
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koemawm.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    pk.fail(26, "alpm: could not lock database");
    let page = koemawm.until(&mut painel, &seen, "the failure", |page| {
        (page.names("label").iter()).any(|label| label.starts_with("Outro programa está mexendo nos pacotes"))
    });
    assert!(!page.says("alpm: could not lock database"), "{}", page.dump());
    assert!(
        page.says("koema-a") && page.find("button", "Atualizar tudo").is_some_and(|b| b.sensitive),
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// "Procurar agora" asks PackageKit to refresh by force and shows the new list.
#[test]
fn the_atualizacoes_page_searches_now() {
    let (mut koemawm, mut painel, _, seen, fake) = open_updates("atualizacoes-procurar", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    koemawm.atualizacoes(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the list", |page| {
        page.says("2 atualizações · 120 MB")
    });
    pk.script
        .lock()
        .unwrap()
        .updates
        .push(private_packagekit::Package::new("koema-b", "3-1", Some(7)));
    seen.click(page.find("button", "Procurar agora").unwrap());
    koemawm.until(&mut painel, &seen, "the new list", |page| {
        page.says("3 atualizações · 120 MB") && page.says("koema-b")
    });
    let refresh = pk.asked_of("RefreshCache");
    assert_eq!(refresh.len(), 1);
    assert!(refresh[0].force && refresh[0].interactive);
    assert_eq!(painel.ended, None);
}

/// PackageKit started by the bus can take seconds to list (11 s on the
/// owner's machine): meanwhile the page says it is looking, not nothing.
#[test]
fn the_atualizacoes_page_says_it_is_looking_while_packagekit_is_slow() {
    let (mut koemawm, mut painel, _, seen, fake) = open_updates("atualizacoes-devagar", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    pk.script.lock().unwrap().hold_list = true;
    koemawm.atualizacoes(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "PackageKit asked", |_| pk.listing());
    let page = koemawm.until(&mut painel, &seen, "looking", |page| {
        page.says("Procurando atualizações")
    });
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    pk.release_list();
    koemawm.until(&mut painel, &seen, "the list", |page| {
        page.says("2 atualizações · 120 MB") && !page.says("Procurando atualizações")
    });
    assert_eq!(painel.ended, None);
}

/// What `pacman.conf` holds back PackageKit would upgrade all the same, so
/// then the page offers no "Atualizar tudo" and says to update in the terminal.
#[test]
fn the_atualizacoes_page_does_not_update_what_pacman_conf_holds_back() {
    let (mut koemawm, mut painel, config, seen, _fake) =
        open_updates("atualizacoes-bloqueio", Some(two_updates()));
    // config is <runtime>/config/koema
    let runtime_dir = config.parent().and_then(Path::parent).unwrap();
    std::fs::write(
        runtime_dir.join("pacman.conf"),
        "[options]\nIgnorePkg = linux\n\n[core]\nInclude = /etc/pacman.d/mirrorlist\n",
    )
    .unwrap();
    koemawm.atualizacoes(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the list and why", |page| {
        page.says("2 atualizações · 120 MB")
            && (page.names("label").iter()).any(|label| label.starts_with("O pacman.conf bloqueia linux"))
    });
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(page.find("button", "Procurar agora").is_some_and(|b| b.sensitive));
    assert_eq!(painel.ended, None);
}

/// Without PackageKit the card is dimmed and says so, and nothing can be asked.
#[test]
fn the_atualizacoes_page_without_the_service_dims_the_card_and_says_so() {
    let (mut koemawm, mut painel, _, seen, _fake) = open_updates("atualizacoes-sem-servico", None);
    koemawm.atualizacoes(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de atualizações não está instalado ou não está rodando.")
    });
    assert!(
        !page.find("button", "Procurar agora").unwrap().sensitive,
        "{}",
        page.dump()
    );
    assert!(page.find("button", "Atualizar tudo").is_none(), "{}", page.dump());
    assert!(!page.says("O sistema está atualizado"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Pictures of the Atualizações page, in both Temas: with updates, running, a failure, up to date,
/// and without the service. Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_atualizacoes_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen, fake) =
        open_updates("fotos-atualizacoes", Some(two_updates()));
    let pk = fake.packagekit.as_ref().unwrap();
    let shoot = |koemawm: &mut Koemawm,
                 painel: &mut Painel,
                 camera: &mut camera::Camera,
                 state: &str,
                 width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.wait(painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            camera.take(
                &mut koemawm.state,
                &output,
                &format!("painel-atualizacoes-{state}-{scheme}-{width}"),
            );
        }
    };
    koemawm.atualizacoes(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the list", |page| page.says("koema-a"));
    shoot(
        &mut koemawm,
        &mut painel,
        &mut camera,
        "com-atualizacoes",
        "larga",
    );
    koemawm.narrow(&mut painel);
    shoot(
        &mut koemawm,
        &mut painel,
        &mut camera,
        "com-atualizacoes",
        "estreita",
    );

    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koemawm.until(&mut painel, &seen, "PackageKit asked", |_| pk.updating());
    pk.progress(8, 40, "linux;6.2.1-1;x86_64;extra");
    koemawm.until(&mut painel, &seen, "downloading", |page| {
        page.says("Baixando · linux")
    });
    shoot(&mut koemawm, &mut painel, &mut camera, "andamento", "estreita");
    pk.fail(2, "no route to host");
    koemawm.until(&mut painel, &seen, "the failure", |page| {
        page.says("Sem conexão com a internet. Confira a rede e tente de novo.")
    });
    shoot(&mut koemawm, &mut painel, &mut camera, "falha", "estreita");

    let page = koemawm.read(&mut painel, &seen);
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koemawm.until(&mut painel, &seen, "PackageKit asked again", |_| pk.updating());
    pk.finish();
    koemawm.until(&mut painel, &seen, "up to date", |page| {
        page.says("O sistema foi atualizado.") && page.says("O sistema está atualizado")
    });
    shoot(&mut koemawm, &mut painel, &mut camera, "atualizado", "estreita");
}

/// The same page without the service, dimmed.
#[test]
#[ignore]
fn pictures_of_the_atualizacoes_page_without_the_service() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen, _fake) = open_updates("fotos-atualizacoes-sem-servico", None);
    koemawm.atualizacoes(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de atualizações não está instalado ou não está rodando.")
    });
    for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
        std::fs::write(config.join("appearance.toml"), look).unwrap();
        koemawm.wait(&mut painel, Duration::from_secs(1));
        let output = koemawm.outputs[0].clone();
        camera.take(
            &mut koemawm.state,
            &output,
            &format!("painel-atualizacoes-sem-servico-{scheme}-larga"),
        );
    }
}

/// A fake `timedated` on the Painel's system bus, all gone with the test.
struct FakeTimedate {
    timedate: Option<private_timedate::Timedate>,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

/// [`open_seen`] with the Painel's system bus started in its runtime folder and, if `clock` (the
/// zone, the automatic time on, the service for it there), the fake `timedated` on it.
fn open_timedate(
    name: &str,
    clock: Option<(&str, bool, bool)>,
) -> (Koemawm, Painel, PathBuf, Seen, FakeTimedate) {
    let mut fake = None;
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let timedate = clock
            .map(|(zone, ntp, can_ntp)| private_timedate::Timedate::start(&bus.address, zone, ntp, can_ntp));
        fake = Some(FakeTimedate { timedate, _bus: bus });
    });
    (koemawm, painel, config, seen, fake.unwrap())
}

impl Koemawm {
    /// The Data e hora page, chosen by the search, once its cards are there.
    fn datahora(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "data e hora");
        self.until(painel, seen, "the Data e hora page", |page| {
            page.says("Fuso horário") && page.says("Acertar a data e a hora")
        })
    }

    /// `text` typed into the text box `name`, replacing what it had, and the page once it shows it.
    fn fill(&mut self, painel: &mut Painel, seen: &Seen, role: &str, name: &str, text: &str) {
        self.tab_to(painel, seen, role, name);
        self.chord(painel, &[CTRL, A]);
        self.type_text(painel, text);
        self.until(painel, seen, "typed", |page| {
            page.nodes()
                .iter()
                .any(|node| node.name == name && node.role == role && seen.text(node) == text)
        });
    }
}

fn the_switch(page: &seen::Screen) -> seen::Node {
    page.find("switch", "Hora automática")
        .cloned()
        .expect("the switch")
}

/// The Data e hora page shows the zone and the automatic time as `timedated`
/// has them and follows another program's changes; a click on the switch asks `SetNTP`, the
/// search finds a zone and a click on it asks `SetTimezone`, both allowing the password prompt.
#[test]
fn the_datahora_page_shows_the_clock_and_changes_the_zone_and_the_automatic_time() {
    let (mut koemawm, mut painel, _, seen, fake) =
        open_timedate("datahora-fuso", Some(("America/Recife", true, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    koemawm.datahora(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the clock", |page| {
        page.says("America/Recife") && page.says("Ligada")
    });
    assert!(page.says("Sistema"), "the group of the page");
    assert!(
        the_switch(&page).chosen && the_switch(&page).sensitive,
        "{}",
        page.dump()
    );
    // automatic: the time by hand waits
    assert!(
        page.says("Desligue a hora automática para acertar à mão."),
        "{}",
        page.dump()
    );
    assert!(!page.find("button", "Acertar").unwrap().sensitive);
    assert!(!text_box(&page, "Hora").unwrap().sensitive);

    // the search: no zone until something is typed; a word finds it, spaces for underscores
    assert!(page.find("button", "America/Sao Paulo").is_none());
    koemawm.fill(
        &mut painel,
        &seen,
        "search box",
        "Buscar um fuso horário",
        "paulo",
    );
    let page = koemawm.until(&mut painel, &seen, "the zone found", |page| {
        page.find("button", "America/Sao Paulo").is_some()
    });
    assert!(page.find("button", "Asia/Tokyo").is_none(), "{}", page.dump());
    seen.click(page.find("button", "America/Sao Paulo").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the zone changed", |page| {
        page.says("America/Sao Paulo") && page.find("button", "America/Sao Paulo").is_none()
    });
    assert_eq!(timedate.timezone(), "America/Sao_Paulo");
    assert!(page.find("search box", "Buscar um fuso horário").is_some());

    // the switch
    seen.click(&the_switch(&page));
    let page = koemawm.until(&mut painel, &seen, "the automatic time off", |page| {
        page.says("Desligada") && page.find("button", "Acertar").is_some_and(|b| b.sensitive)
    });
    assert!(!timedate.ntp());
    assert!(text_box(&page, "Hora").unwrap().sensitive);
    assert!(!page.says("Desligue a hora automática para acertar à mão."));
    let script = timedate.script.lock().unwrap();
    assert_eq!(
        script
            .changes
            .iter()
            .map(|c| (c.method.as_str(), c.argument.as_str()))
            .collect::<Vec<_>>(),
        [("SetTimezone", "America/Sao_Paulo"), ("SetNTP", "false")]
    );
    assert_eq!(script.interactive, [true, true]);
    drop(script);

    // another program switches it on and moves the zone: followed
    timedate.switch_elsewhere(true);
    timedate.move_elsewhere("Asia/Tokyo");
    koemawm.until(&mut painel, &seen, "the other program's changes", |page| {
        page.says("Asia/Tokyo") && page.says("Ligada")
    });
    assert_eq!(
        timedate.script.lock().unwrap().changes.len(),
        2,
        "no change of ours"
    );
    assert_eq!(painel.ended, None);
}

/// With the automatic time off, a date and a time typed and Acertar ask
/// `SetTime` for that wall clock in the zone (not relative, allowing the prompt); nonsense is said
/// in plain words and asks nothing.
#[test]
fn the_datahora_page_sets_the_time_by_hand_and_refuses_nonsense() {
    let (mut koemawm, mut painel, _, seen, fake) = open_timedate("datahora-hora", Some(("UTC", false, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    koemawm.datahora(&mut painel, &seen);
    // the entries start with the time of the moment
    let page = koemawm.until(&mut painel, &seen, "the entries", |page| {
        page.find("button", "Acertar").is_some_and(|b| b.sensitive)
            && text_box(page, "Data").is_some_and(|date| seen.text(&date).len() == 10)
    });
    assert_eq!(seen.text(&text_box(&page, "Hora").unwrap()).len(), 5);

    koemawm.fill(&mut painel, &seen, "text box", "Data", "amanha");
    koemawm.fill(&mut painel, &seen, "text box", "Hora", "14:30");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the nonsense said", |page| {
        page.says("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
    });
    assert!(timedate.script.lock().unwrap().changes.is_empty());

    koemawm.fill(&mut painel, &seen, "text box", "Data", "31/12/2026");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the time asked", |_| {
        !timedate.script.lock().unwrap().changes.is_empty()
    });
    let script = timedate.script.lock().unwrap();
    assert_eq!(script.changes.len(), 1);
    assert_eq!(
        (
            script.changes[0].method.as_str(),
            script.changes[0].argument.as_str()
        ),
        ("SetTime", "1798727400000000")
    );
    assert_eq!(script.interactive, [true]);
    drop(script);
    koemawm.until(&mut painel, &seen, "the nonsense gone", |page| {
        !page.says("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
    });
}

/// A refusal is said in plain words and the page keeps what the service has.
#[test]
fn the_datahora_page_says_a_refusal() {
    let (mut koemawm, mut painel, _, seen, fake) =
        open_timedate("datahora-recusa", Some(("UTC", true, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    timedate.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koemawm.datahora(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the clock", |page| page.says("Ligada"));
    seen.click(&the_switch(&page));
    let page = koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a data e a hora: o sistema não autorizou.")
    });
    assert!(
        the_switch(&page).chosen,
        "the switch is what the service has: {}",
        page.dump()
    );
    assert!(timedate.ntp());
    assert_eq!(painel.ended, None);
}

/// A system without a service for the automatic time says so and its switch waits.
#[test]
fn the_datahora_page_says_a_system_has_no_automatic_time() {
    let (mut koemawm, mut painel, _, seen, _fake) =
        open_timedate("datahora-sem-ntp", Some(("UTC", false, false)));
    koemawm.datahora(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the note", |page| {
        page.says("Este sistema não tem um serviço de hora automática (como o systemd-timesyncd).")
    });
    assert!(!the_switch(&page).sensitive, "{}", page.dump());
}

/// Without `timedated` the cards are dimmed and say so, and nothing waits on it.
#[test]
fn the_datahora_page_without_the_service_dims_the_cards_and_says_so() {
    let (mut koemawm, mut painel, _, seen, _fake) = open_timedate("datahora-ausente", None);
    koemawm.datahora(&mut painel, &seen);
    let page = koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de data e hora não está instalado ou não está rodando.")
    });
    assert!(!the_switch(&page).sensitive, "{}", page.dump());
    assert!(!page.find("button", "Acertar").unwrap().sensitive);
    assert!(!text_box(&page, "Data").unwrap().sensitive);
    assert!(
        !page
            .find("search box", "Buscar um fuso horário")
            .unwrap()
            .sensitive
    );
    assert_eq!(painel.ended, None);
}

/// The clock's 12 or 24 hours is the Barra de Tarefas page's, and the Data e
/// hora page's button goes there.
#[test]
fn the_datahora_page_points_to_the_barra_de_tarefas_page_for_the_clock_format() {
    let (mut koemawm, mut painel, _, seen, _fake) =
        open_timedate("datahora-formato", Some(("UTC", true, true)));
    let page = koemawm.datahora(&mut painel, &seen);
    assert!(
        !page.says("Formato da hora"),
        "the format is not on this page: {}",
        page.dump()
    );
    seen.click(
        page.find("button", "Formato do relógio: Barra de Tarefas")
            .unwrap(),
    );
    koemawm.until(&mut painel, &seen, "the Barra de Tarefas page", |page| {
        page.says("Barra de Tarefas") && !page.says("Acertar a data e a hora")
    });
}

/// The picture of the Data e hora page in both Temas, for looking at.
#[test]
#[ignore]
fn pictures_of_the_datahora_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen, fake) =
        open_timedate("fotos-datahora", Some(("America/Sao_Paulo", false, true)));
    let timedate = fake.timedate.as_ref().unwrap();
    let mut shoot = |koemawm: &mut Koemawm, painel: &mut Painel, state: &str, width: &str| {
        for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
            std::fs::write(config.join("appearance.toml"), look).unwrap();
            koemawm.wait(painel, Duration::from_secs(1));
            let output = koemawm.outputs[0].clone();
            camera.take(
                &mut koemawm.state,
                &output,
                &format!("painel-datahora-{state}-{scheme}-{width}"),
            );
        }
    };
    koemawm.datahora(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the entries", |page| {
        text_box(page, "Data").is_some_and(|date| seen.text(&date).len() == 10)
    });
    shoot(&mut koemawm, &mut painel, "manual", "larga");
    koemawm.fill(
        &mut painel,
        &seen,
        "search box",
        "Buscar um fuso horário",
        "america",
    );
    koemawm.until(&mut painel, &seen, "the zones", |page| {
        page.find("button", "America/Recife").is_some()
    });
    shoot(&mut koemawm, &mut painel, "busca", "larga");
    koemawm.narrow(&mut painel);
    shoot(&mut koemawm, &mut painel, "busca", "estreita");
    timedate.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    koemawm.fill(&mut painel, &seen, "text box", "Data", "amanha");
    koemawm.type_key(&mut painel, ENTER);
    koemawm.until(&mut painel, &seen, "the nonsense said", |page| {
        page.says("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
    });
    shoot(&mut koemawm, &mut painel, "erro", "estreita");
}

/// The same page without the service, dimmed.
#[test]
#[ignore]
fn pictures_of_the_datahora_page_without_the_service() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koemawm, mut painel, config, seen, _fake) = open_timedate("fotos-datahora-sem-servico", None);
    koemawm.datahora(&mut painel, &seen);
    koemawm.until(&mut painel, &seen, "the explanation", |page| {
        page.says("O serviço de data e hora não está instalado ou não está rodando.")
    });
    for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
        std::fs::write(config.join("appearance.toml"), look).unwrap();
        koemawm.wait(&mut painel, Duration::from_secs(1));
        let output = koemawm.outputs[0].clone();
        camera.take(
            &mut koemawm.state,
            &output,
            &format!("painel-datahora-sem-servico-{scheme}-larga"),
        );
    }
}

/// [`open_seen`] with the session bus the Painel has in its runtime folder started, and `args`
/// (like `--pagina atualizacoes`) given to the Painel when it starts.
fn open_on_session(
    name: &str,
    args: &str,
) -> (Koemawm, Painel, PathBuf, Seen, seen::private_bus::Bus, PathBuf) {
    let mut bus = None;
    let mut runtime = PathBuf::new();
    let (koemawm, painel, config, seen) = open_seen(name, |runtime_dir| {
        bus = Some(seen::private_bus::Bus::session(runtime_dir));
        std::fs::write(runtime_dir.join("painel-args"), args).unwrap();
        runtime = runtime_dir.to_owned();
    });
    (koemawm, painel, config, seen, bus.unwrap(), runtime)
}

/// `--pagina` opens the Painel on that page.
#[test]
fn the_painel_started_with_pagina_shows_that_page() {
    let (mut koemawm, mut painel, _, seen, _bus, _) =
        open_on_session("painel-pagina", "--pagina atualizacoes");
    koemawm.until(&mut painel, &seen, "the Atualizações page", |page| {
        page.says("Atualizações do sistema")
    });
    assert_eq!(painel.ended, None);
}

/// A second start with `--pagina` on a Painel that is open switches its page
/// and ends by itself, leaving the one Painel.
#[test]
fn a_second_start_with_pagina_switches_the_page_of_the_open_painel() {
    let (mut koemawm, mut painel, config, seen, bus, runtime) = open_on_session("painel-pagina-segunda", "");
    let page = koemawm.read(&mut painel, &seen);
    assert!(!page.says("Atualizações do sistema"), "{}", page.dump());
    let home = runtime.join("home");
    let second = std::cell::RefCell::new(
        Command::new(env!("CARGO_BIN_EXE_koema-painel"))
            .env_clear()
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", runtime.join("config"))
            .env("XDG_DATA_HOME", runtime.join("data"))
            .env("XDG_CACHE_HOME", runtime.join("cache"))
            .env("GSETTINGS_BACKEND", "memory")
            .env("GTK_A11Y", "none")
            .args(["--config-dir"])
            .arg(&config)
            .args(["--pagina", "atualizacoes"])
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let ended = std::cell::Cell::new(None);
    koemawm.until(
        &mut painel,
        &seen,
        "the Atualizações page, the second start gone",
        |page| {
            if ended.get().is_none() {
                ended.set(second.borrow_mut().try_wait().unwrap());
            }
            ended.get().is_some() && page.says("Atualizações do sistema")
        },
    );
    assert!(ended.get().unwrap().success(), "{:?}", ended.get());
    assert_eq!(painel.ended, None);
}

/// The Usuários page's accounts card: the fake AccountsService with the own account, Maria Souza,
/// "maria", an administrator, and joao (a common user) and ana (a common user), and the greetd file
/// of the test's folder if `greetd`. Gives the runtime folder, where the fake helper and the file are.
fn open_contas(name: &str, service: bool, greetd: bool) -> (Koemawm, Painel, PathBuf, Seen, FakeAccounts) {
    let mut fake = None;
    let mut folder = PathBuf::new();
    let (koemawm, painel, _, seen) = open_seen(name, |runtime_dir| {
        folder = runtime_dir.to_owned();
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = service.then(|| {
            let accounts = private_accounts::Accounts::start(
                &bus.address,
                own_uid(),
                "maria",
                "Maria Souza",
                true,
                &icons,
            );
            accounts.add_user(own_uid() + 1, "joao", "Joao Lima", false);
            accounts.add_user(own_uid() + 2, "ana", "Ana Dias", false);
            accounts
        });
        if greetd {
            fake_autologin::write_config(runtime_dir, "");
        }
        fake = Some(FakeAccounts {
            accounts,
            icons,
            _bus: bus,
        });
    });
    (koemawm, painel, folder, seen, fake.unwrap())
}

impl Koemawm {
    /// The Usuários page once the accounts card has its rows.
    fn contas(&mut self, painel: &mut Painel, seen: &Seen) -> seen::Screen {
        self.go(painel, seen, "usuarios");
        self.until(painel, seen, "the accounts", |page| {
            page.says("Contas do computador") && row_button(page, "Apagar", "joao").is_some()
        })
    }
}

/// The button `name` of the row of the account `login`: its buttons come just before its switch.
fn row_button<'a>(page: &'a seen::Screen, name: &str, login: &str) -> Option<&'a seen::Node> {
    let nodes = page.nodes();
    let switch = format!("Login automático de {login}");
    let at = nodes
        .iter()
        .position(|node| node.role == "switch" && node.name == switch)?;
    nodes[..at]
        .iter()
        .rev()
        .take_while(|node| node.role != "switch")
        .find(|node| node.role == "button" && node.name == name)
}

impl Koemawm {
    /// Flips the check box `name` with the keyboard (a GtkCheckButton has no action to click),
    /// searching forward, or backward if `back`, from where the keyboard is.
    fn flip(&mut self, painel: &mut Painel, seen: &Seen, name: &str, back: bool) {
        let before = self
            .read(painel, seen)
            .find("checkbox", name)
            .map(|check| check.chosen);
        if back {
            self.back_to(painel, seen, "checkbox", name);
        } else {
            self.tab_to(painel, seen, "checkbox", name);
        }
        self.type_key(painel, SPACE);
        self.until(painel, seen, "the check box flipped", |page| {
            page.find("checkbox", name).map(|check| check.chosen) != before
        });
    }
}

fn button_is(page: &seen::Screen, name: &str) -> Option<bool> {
    page.find("button", name).map(|button| button.sensitive)
}

/// The list shows each account with its login name and type; the own account is
/// not deleted and the last administrator does not become a common one, each with its reason on
/// the row; a type is changed (allowing the password prompt) and the rule follows it.
#[test]
fn the_usuarios_page_lists_the_accounts_and_keeps_the_own_one_and_the_last_administrator() {
    let (mut koemawm, mut painel, _, seen, fake) = open_contas("contas-lista", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koemawm.contas(&mut painel, &seen);
    for line in [
        "maria · Administrador · sua conta",
        "joao · Comum",
        "ana · Comum",
        "Joao Lima",
        "Ana Dias",
    ] {
        assert!(page.says(line), "{line}\n{}", page.dump());
    }
    assert!(
        page.says("A sua própria conta não pode ser apagada. É a única conta de administrador: precisa continuar sendo."),
        "{}",
        page.dump()
    );
    assert_eq!(
        row_button(&page, "Apagar", "maria").map(|button| button.sensitive),
        Some(false)
    );
    assert_eq!(
        row_button(&page, "Tornar comum", "maria").map(|button| button.sensitive),
        Some(false)
    );
    assert_eq!(
        row_button(&page, "Apagar", "joao").map(|button| button.sensitive),
        Some(true)
    );
    assert_eq!(
        row_button(&page, "Tornar administrador", "joao").map(|button| button.sensitive),
        Some(true)
    );

    seen.click(row_button(&page, "Tornar administrador", "joao").unwrap());
    let page = koemawm.until(&mut painel, &seen, "joao an administrator", |page| {
        page.says("joao · Administrador")
    });
    assert_eq!(accounts.kind_of("joao"), Some(1));
    assert_eq!(accounts.script.lock().unwrap().kinds, [("joao".to_owned(), 1)]);
    assert_eq!(accounts.script.lock().unwrap().interactive, [true]);
    // two administrators now: the own one may lose the type, and still is not deleted
    assert_eq!(
        row_button(&page, "Tornar comum", "maria").map(|button| button.sensitive),
        Some(true),
        "{}",
        page.dump()
    );
    assert_eq!(
        row_button(&page, "Apagar", "maria").map(|button| button.sensitive),
        Some(false)
    );
    assert!(
        page.says("A sua própria conta não pode ser apagada."),
        "{}",
        page.dump()
    );
    // a refusal is said in plain words and the type stays
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.Accounts.Error.PermissionDenied");
    seen.click(row_button(&page, "Tornar comum", "joao").unwrap());
    koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert_eq!(accounts.kind_of("joao"), Some(1));
    assert_eq!(painel.ended, None);
}

/// Without AccountsService the card is dimmed and says so.
#[test]
fn the_usuarios_page_without_the_service_dims_the_accounts_card() {
    let (mut koemawm, mut painel, _, seen, _fake) = open_contas("contas-sem-servico", false, true);
    koemawm.go(&mut painel, &seen, "usuarios");
    let page = koemawm.until(&mut painel, &seen, "the card", |page| {
        page.says("Contas do computador") && page.find("button", "Adicionar conta").is_some()
    });
    assert_eq!(
        button_is(&page, "Adicionar conta"),
        Some(false),
        "{}",
        page.dump()
    );
    assert!(row_button(&page, "Apagar", "joao").is_none());
    assert_eq!(painel.ended, None);
}

/// A new account is made from the form: its login follows the name until it is
/// edited, a bad login keeps Criar conta dimmed, the type is chosen, and with the password set at
/// the first login the service gets the type and `SetPasswordMode` 1 (allowing the prompt).
#[test]
fn a_new_account_is_created_with_its_password_set_at_the_first_login() {
    let (mut koemawm, mut painel, _, seen, fake) = open_contas("contas-criar", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koemawm.contas(&mut painel, &seen);
    seen.click(page.find("button", "Adicionar conta").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da nova conta").is_some_and(|name| name.focused)
    });
    assert_eq!(
        button_is(&koemawm.read(&mut painel, &seen), "Criar conta"),
        Some(false)
    );
    koemawm.type_text(&mut painel, "rui santos");
    let page = koemawm.until(&mut painel, &seen, "the login suggested", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login) == "rui")
    });
    assert_eq!(button_is(&page, "Criar conta"), Some(true), "{}", page.dump());
    // a login that is not one keeps the button dimmed
    koemawm.type_key(&mut painel, TAB);
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "rui bad");
    let page = koemawm.until(&mut painel, &seen, "the bad login", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login) == "rui bad")
    });
    assert_eq!(button_is(&page, "Criar conta"), Some(false), "{}", page.dump());
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "rui");
    let page = koemawm.until(&mut painel, &seen, "the good login", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    koemawm.flip(&mut painel, &seen, "Administrador", false);
    seen.click(page.find("button", "Criar conta").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the account", |page| {
        page.says("rui · Administrador") && page.find("button", "Adicionar conta").is_some()
    });
    assert!(
        page.find("button", "Criar conta").is_none(),
        "the form closed\n{}",
        page.dump()
    );
    koemawm.until(&mut painel, &seen, "the password mode", |_| {
        !accounts.script.lock().unwrap().modes.is_empty()
    });
    let script = accounts.script.lock().unwrap();
    assert_eq!(script.created, [("rui".to_owned(), "rui santos".to_owned(), 1)]);
    assert_eq!(script.modes, [("rui".to_owned(), 1)]);
    assert!(script.passwords.is_empty());
    assert_eq!(script.interactive, [true, true]);
    assert_eq!(painel.ended, None);
}

/// With an initial password the service gets only a crypted hash of it; Criar
/// conta waits until the two agree, the entries are empty afterwards, and the password is never in
/// the tree; a login that exists is refused in the service's words and the form stays.
#[test]
fn a_new_account_with_an_initial_password_gives_the_service_only_its_hash() {
    let (mut koemawm, mut painel, _, seen, fake) = open_contas("contas-senha", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koemawm.contas(&mut painel, &seen);
    seen.click(page.find("button", "Adicionar conta").unwrap());
    koemawm.until(&mut painel, &seen, "the form", |page| {
        text_box(page, "Nome da nova conta").is_some_and(|name| name.focused)
    });
    koemawm.type_text(&mut painel, "joao outro");
    koemawm.type_key(&mut painel, TAB);
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "joao");
    koemawm.until(&mut painel, &seen, "the login", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    koemawm.flip(&mut painel, &seen, "Definir a senha no primeiro login", false);
    type_secret(&mut koemawm, &mut painel, &seen, "Senha inicial", "umasenhaboa");
    let page = koemawm.read(&mut painel, &seen);
    assert_eq!(
        button_is(&page, "Criar conta"),
        Some(false),
        "no repetition yet\n{}",
        page.dump()
    );
    koemawm.type_key(&mut painel, ENTER);
    type_secret(
        &mut koemawm,
        &mut painel,
        &seen,
        "Repetir a senha inicial",
        "umasenhaboa",
    );
    let page = koemawm.until(&mut painel, &seen, "agreed", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    assert!(!page.dump().contains("umasenhaboa"), "{}", page.dump());
    // the login exists: refused in the service's words, the form stays
    seen.click(page.find("button", "Criar conta").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.nodes()
            .iter()
            .any(|node| node.name.contains("already exists"))
    });
    assert!(page.find("button", "Criar conta").is_some(), "{}", page.dump());
    assert!(accounts.script.lock().unwrap().passwords.is_empty());
    // another login: made, with a hash
    koemawm.until(&mut painel, &seen, "the keyboard on the login", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| login.focused)
    });
    koemawm.chord(&mut painel, &[CTRL, A]);
    koemawm.type_text(&mut painel, "joao2");
    koemawm.until(&mut painel, &seen, "typed", |page| {
        text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login) == "joao2")
    });
    // the passwords were emptied when they were sent: typed again, three Tabs on (the check boxes)
    for _ in 0..3 {
        koemawm.type_key(&mut painel, TAB);
    }
    type_secret(&mut koemawm, &mut painel, &seen, "Senha inicial", "umasenhaboa");
    koemawm.type_key(&mut painel, ENTER);
    type_secret(
        &mut koemawm,
        &mut painel,
        &seen,
        "Repetir a senha inicial",
        "umasenhaboa",
    );
    let page = koemawm.until(&mut painel, &seen, "agreed", |page| {
        button_is(page, "Criar conta") == Some(true)
    });
    seen.click(page.find("button", "Criar conta").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the account", |page| {
        page.says("joao2 · Comum")
    });
    assert!(!page.dump().contains("umasenhaboa"), "{}", page.dump());
    let script = accounts.script.lock().unwrap();
    let [(who, hashed)] = &script.passwords[..] else {
        panic!("one password: {:?}", script.passwords)
    };
    assert_eq!(who, "joao2");
    assert!(hashed.starts_with("$y$") && koema_shell::accounts::hash::verify("umasenhaboa", hashed));
    assert!(script.modes.is_empty());
    drop(script);
    // the form is empty when it opens again
    seen.click(page.find("button", "Adicionar conta").unwrap());
    koemawm.until(&mut painel, &seen, "an empty form", |page| {
        text_box(page, "Nome da nova conta").is_some_and(|name| seen.text(&name).is_empty())
            && text_box(page, "Nome de login da nova conta").is_some_and(|login| seen.text(&login).is_empty())
    });
    assert_eq!(painel.ended, None);
}

/// Apagar on a long list shows the question in the window (it is under the list;
/// the page used to jump to the top, and the question was out of sight).
#[test]
fn the_question_to_delete_an_account_is_in_view_on_a_long_list() {
    let (mut koemawm, mut painel, _, seen, fake) = open_contas("contas-apagar-a-vista", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    koemawm.contas(&mut painel, &seen);
    for n in 0..10 {
        accounts.add_user(
            own_uid() + 10 + n,
            &format!("extra{n}"),
            &format!("Extra {n}"),
            false,
        );
    }
    let page = koemawm.until(&mut painel, &seen, "the long list", |page| {
        row_button(page, "Apagar", "extra9").is_some()
    });
    let (_, _, _, window_height) = seen.extents(page.all("window")[0]);
    // the last row is under the fold, and so is where the question will be
    let last = row_button(&page, "Apagar", "extra9").unwrap();
    assert!(
        seen.extents(last).1 >= window_height,
        "the list must be longer than the window"
    );
    seen.click(row_button(&page, "Apagar", "joao").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question in view", |page| {
        page.find("button", "Apagar a conta").is_some_and(|button| {
            let (_, y, _, height) = seen.extents(button);
            y >= 0 && y + height <= window_height
        })
    });
    assert!(
        page.says("Apagar a conta de Joao Lima (joao)?"),
        "{}",
        page.dump()
    );
}

/// An account is deleted after a question that asks about the home folder;
/// Cancelar and Esc delete nothing; a refusal is said.
#[test]
fn an_account_is_deleted_after_a_question_about_its_home_folder() {
    let (mut koemawm, mut painel, _, seen, fake) = open_contas("contas-apagar", true, true);
    let accounts = fake.accounts.as_ref().unwrap();
    let page = koemawm.contas(&mut painel, &seen);
    seen.click(row_button(&page, "Apagar", "ana").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.says("Apagar a conta de Ana Dias (ana)?")
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    let page = koemawm.until(&mut painel, &seen, "no question", |page| {
        !page.says("Apagar a conta de Ana Dias (ana)?")
    });
    assert!(accounts.script.lock().unwrap().deleted.is_empty());
    // joao, with the home folder
    seen.click(row_button(&page, "Apagar", "joao").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.says("Apagar a conta de Joao Lima (joao)?")
    });
    let files = "Apagar também a pasta pessoal e os arquivos da conta";
    let kept = page
        .find("checkbox", files)
        .unwrap_or_else(|| panic!("{}", page.dump()));
    assert!(!kept.chosen, "kept by default");
    koemawm.flip(&mut painel, &seen, files, true);
    seen.click(page.find("button", "Apagar a conta").unwrap());
    koemawm.until(&mut painel, &seen, "joao gone", |page| {
        row_button(page, "Apagar", "joao").is_none()
    });
    assert_eq!(accounts.logins(), ["maria", "ana"]);
    // ana, keeping the folder, and a refusal first
    accounts.script.lock().unwrap().refused = Some("org.freedesktop.Accounts.Error.PermissionDenied");
    let page = koemawm.read(&mut painel, &seen);
    seen.click(row_button(&page, "Apagar", "ana").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Apagar a conta").is_some()
    });
    seen.click(page.find("button", "Apagar a conta").unwrap());
    koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar a conta: o sistema não autorizou.")
    });
    assert_eq!(accounts.logins(), ["maria", "ana"]);
    accounts.script.lock().unwrap().refused = None;
    let page = koemawm.read(&mut painel, &seen);
    seen.click(row_button(&page, "Apagar", "ana").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Apagar a conta").is_some()
    });
    seen.click(page.find("button", "Apagar a conta").unwrap());
    koemawm.until(&mut painel, &seen, "ana gone", |page| {
        row_button(page, "Apagar", "ana").is_none()
    });
    let script = accounts.script.lock().unwrap();
    let uid = i64::from(own_uid());
    assert_eq!(
        script.deleted,
        [(uid + 1, true), (uid + 2, false)],
        "the refused one never counted"
    );
    assert!(script.interactive.iter().all(|asked| *asked));
    drop(script);
    assert_eq!(painel.ended, None);
}

/// The automatic login is read from the greetd file and switched by the helper
/// (`on <user>` and `off`), which replaces the user, not stacking sections; another program's
/// change of the file is followed; a refusal of the password window is said and nothing changes.
#[test]
fn the_automatic_login_is_read_from_the_greetd_file_and_switched_by_the_helper() {
    let (mut koemawm, mut painel, folder, seen, _fake) = open_contas("contas-login-automatico", true, true);
    let page = koemawm.contas(&mut painel, &seen);
    let switch = |page: &seen::Screen, login: &str| {
        page.find("switch", &format!("Login automático de {login}"))
            .cloned()
            .unwrap()
    };
    assert!(
        switch(&page, "joao").sensitive && !switch(&page, "joao").chosen,
        "{}",
        page.dump()
    );
    assert!(!page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema."));
    let file = fake_autologin::config(&folder);

    seen.click(&switch(&page, "joao"));
    let page = koemawm.until(&mut painel, &seen, "joao on", |page| {
        page.find("switch", "Login automático de joao")
            .is_some_and(|switch| switch.chosen)
    });
    assert_eq!(fake_autologin::calls(&folder), ["on joao"]);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.ends_with("[initial_session]\ncommand = \"koemawm --real-session\"\nuser = \"joao\"\n"),
        "{text}"
    );
    assert!(
        text.starts_with("[terminal]\nvt = 1\n"),
        "the rest is kept\n{text}"
    );
    // another account: replaces
    seen.click(&switch(&page, "ana"));
    let page = koemawm.until(&mut painel, &seen, "ana on", |page| {
        page.find("switch", "Login automático de ana")
            .is_some_and(|switch| switch.chosen)
            && page
                .find("switch", "Login automático de joao")
                .is_some_and(|switch| !switch.chosen)
    });
    assert_eq!(fake_autologin::calls(&folder), ["on joao", "on ana"]);
    assert_eq!(
        std::fs::read_to_string(&file)
            .unwrap()
            .matches("[initial_session]")
            .count(),
        1
    );
    // a refusal of the password window: said, and the switch is as the file says
    fake_autologin::end_with(&folder, 126);
    seen.click(&switch(&page, "maria"));
    let page = koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar o login automático: a senha de administrador não foi dada ou não foi aceita.")
    });
    assert!(
        !switch(&page, "maria").chosen && switch(&page, "ana").chosen,
        "{}",
        page.dump()
    );
    std::fs::remove_file(folder.join("autologin-helper.exit")).unwrap();
    // off
    seen.click(&switch(&page, "ana"));
    koemawm.until(&mut painel, &seen, "off", |page| {
        page.find("switch", "Login automático de ana")
            .is_some_and(|switch| !switch.chosen && switch.sensitive)
    });
    assert_eq!(
        fake_autologin::calls(&folder),
        ["on joao", "on ana", "on maria", "off"]
    );
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("initial_session")
    );
    // another program turns it on
    std::fs::write(
        &file,
        "[initial_session]\ncommand = \"koemawm --real-session\"\nuser = \"joao\"\n",
    )
    .unwrap();
    koemawm.until(&mut painel, &seen, "followed", |page| {
        page.find("switch", "Login automático de joao")
            .is_some_and(|switch| switch.chosen)
    });
    assert_eq!(painel.ended, None);
}

/// Without greetd's file of the KoemaOS (plain Arch) the switches are dimmed and
/// the page says why; when the file appears they come alive.
#[test]
fn without_the_greetd_file_the_automatic_login_is_dimmed_and_says_why() {
    let (mut koemawm, mut painel, folder, seen, _fake) = open_contas("contas-sem-greetd", true, false);
    let page = koemawm.contas(&mut painel, &seen);
    assert!(
        page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema."),
        "{}",
        page.dump()
    );
    assert!(!page.find("switch", "Login automático de joao").unwrap().sensitive);
    // the rest of the card works
    assert_eq!(
        row_button(&page, "Apagar", "joao").map(|button| button.sensitive),
        Some(true)
    );
    fake_autologin::write_config(&folder, "");
    koemawm.until(&mut painel, &seen, "the file", |page| {
        page.find("switch", "Login automático de joao").is_some_and(|switch| switch.sensitive)
            && !page.says("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema.")
    });
    assert!(fake_autologin::calls(&folder).is_empty());
    assert_eq!(painel.ended, None);
}

/// Pictures of the accounts card, in both Temas: the list with the automatic login on, the form of
/// a new account, the question of a deletion, and the card without greetd. Run with the folder for
/// the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_contas_card() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (case, greetd) in [("lista", true), ("sem-greetd", false)] {
        let (mut koemawm, mut painel, folder, seen, fake) =
            open_contas(&format!("fotos-contas-{case}"), true, greetd);
        let config = folder.join("config/koema");
        let shoot = |koemawm: &mut Koemawm,
                     painel: &mut Painel,
                     camera: &mut camera::Camera,
                     state: &str,
                     width: &str| {
            for (scheme, look) in [("escuro", ""), ("claro", "color_scheme = \"light\"\n")] {
                std::fs::write(config.join("appearance.toml"), look).unwrap();
                koemawm.wait(painel, Duration::from_secs(1));
                let output = koemawm.outputs[0].clone();
                camera.take(
                    &mut koemawm.state,
                    &output,
                    &format!("painel-contas-{case}-{state}-{scheme}-{width}"),
                );
            }
        };
        // a photo for joao, as the service keeps it
        let photo = fake.icons.join("foto.png");
        {
            let mut encoder = png::Encoder::new(std::fs::File::create(&photo).unwrap(), 64, 64);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let pixels: Vec<u8> = (0..64u32)
                .flat_map(|y| (0..64u32).flat_map(move |x| [(x * 4) as u8, (y * 4) as u8, 160]))
                .collect();
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
        let accounts = fake.accounts.as_ref().unwrap();
        let joao = format!("/org/freedesktop/Accounts/User{}", own_uid() + 1);
        accounts.service.set(
            &joao,
            "org.freedesktop.Accounts.User",
            "IconFile",
            glib::variant::ToVariant::to_variant(&photo.to_string_lossy().to_string()),
        );
        let page = koemawm.contas(&mut painel, &seen);
        koemawm.wait(&mut painel, Duration::from_millis(500));
        if greetd {
            seen.click(page.find("switch", "Login automático de joao").unwrap());
            koemawm.until(&mut painel, &seen, "joao on", |page| {
                page.find("switch", "Login automático de joao")
                    .is_some_and(|switch| switch.chosen)
            });
        }
        for width in ["larga", "estreita"] {
            if width == "estreita" {
                koemawm.narrow(&mut painel);
            }
            shoot(&mut koemawm, &mut painel, &mut camera, "lista", width);
        }
        if greetd {
            let page = koemawm.read(&mut painel, &seen);
            seen.click(row_button(&page, "Apagar", "ana").unwrap());
            koemawm.until(&mut painel, &seen, "the question", |page| {
                page.says("Apagar a conta de Ana Dias (ana)?")
            });
            shoot(&mut koemawm, &mut painel, &mut camera, "apagar", "estreita");
            let page = koemawm.read(&mut painel, &seen);
            seen.click(page.find("button", "Cancelar").unwrap());
            let page = koemawm.until(&mut painel, &seen, "closed", |page| {
                page.find("button", "Adicionar conta").is_some()
            });
            seen.click(page.find("button", "Adicionar conta").unwrap());
            koemawm.until(&mut painel, &seen, "the form", |page| {
                text_box(page, "Nome da nova conta").is_some_and(|name| name.focused)
            });
            koemawm.type_text(&mut painel, "rui santos");
            koemawm.until(&mut painel, &seen, "the login", |page| {
                button_is(page, "Criar conta") == Some(true)
            });
            koemawm.flip(&mut painel, &seen, "Definir a senha no primeiro login", false);
            type_secret(&mut koemawm, &mut painel, &seen, "Senha inicial", "umasenhaboa");
            shoot(&mut koemawm, &mut painel, &mut camera, "formulario", "estreita");
        }
    }
}

// The screen chooser, `koema-painel --escolher-tela`, which
// xdg-desktop-portal-wlr runs as its chooser_cmd.

/// The two monitors, as the portal lists them (`chooser_type=dmenu`).
const TWO_MONITORS: &str =
    "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\nMonitor: HDMI-A-1 LG Electronics 27GL (HDMI-A-1)\n";

/// The chooser asked about `list`, its window open and shown; what it printed and its log are in
/// `runtime_dir`. The list is its standard input as the portal gives it, and the connection to
/// koemaWM is another descriptor.
fn chooser(name: &str, list: &str) -> (Koemawm, Painel, PathBuf, Seen) {
    let runtime_dir = runtime_dir(name);
    std::fs::write(runtime_dir.join("lista"), list).unwrap();
    let seen = Seen::start(name);
    let mut koemawm = Koemawm::new();
    let (server_end, client_end) = UnixStream::pair().unwrap();
    koemawm
        .state
        .display_handle
        .insert_client(server_end, Arc::new(ClientState::default()))
        .unwrap();
    let mut args: Vec<String> = [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "GDK_BACKEND",
        "GSK_RENDERER",
        "KOEMAWM_SOCKET",
    ]
    .iter()
    .flat_map(|var| ["-u".to_owned(), var.to_string()])
    .collect();
    args.extend([
        "WAYLAND_SOCKET=3".to_owned(),
        format!("XDG_RUNTIME_DIR={}", runtime_dir.display()),
        // an address that leads nowhere: never the user's session bus
        format!(
            "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
            runtime_dir.join("no-bus").display()
        ),
        format!("HOME={}", runtime_dir.join("home").display()),
        format!("XDG_CONFIG_HOME={}", runtime_dir.join("config").display()),
        format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()),
        format!(
            "XDG_CACHE_HOME={}",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache").display()
        ),
        "LC_ALL=C.UTF-8".to_owned(),
        "GTK_A11Y=atspi".to_owned(),
        format!("AT_SPI_BUS_ADDRESS={}", seen.address()),
        "GSETTINGS_BACKEND=memory".to_owned(),
        "XDG_CURRENT_DESKTOP=Koema".to_owned(),
        "sh".to_owned(),
        "-c".to_owned(),
        // the connection, which is this process's standard input, moves to 3 before the list
        // takes its place
        r#"exec "$0" --escolher-tela 3<&0 <"$1" >"$2" 2>"$3""#.to_owned(),
        env!("CARGO_BIN_EXE_koema-painel").to_owned(),
        runtime_dir.join("lista").display().to_string(),
        runtime_dir.join("escolha").display().to_string(),
        runtime_dir.join("painel.log").display().to_string(),
    ]);
    let child = Command::new("env")
        .args(args)
        .stdin(Stdio::from(OwnedFd::from(client_end)))
        .spawn()
        .unwrap();
    let mut painel = Painel {
        child,
        ended: None,
        socket: None,
        asking: Vec::new(),
    };
    let log = runtime_dir.join("painel.log");
    koemawm.run_until(&mut painel, &log, "the chooser's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    (koemawm, painel, runtime_dir, seen)
}

/// Runs koemaWM until the chooser ends: how it ended and what it printed.
fn chooser_ended(koemawm: &mut Koemawm, painel: &mut Painel, runtime_dir: &Path) -> (ExitStatus, String) {
    let deadline = Instant::now() + TIMEOUT;
    while painel.ended.is_none() {
        koemawm.turn(painel);
        assert!(Instant::now() < deadline, "the chooser did not end");
        thread::sleep(Duration::from_millis(5));
    }
    let printed = std::fs::read_to_string(runtime_dir.join("escolha")).unwrap();
    (painel.ended.unwrap(), printed)
}

/// It asks in Portuguese, the first monitor is the one chosen if Enter is all the user does, the
/// arrow keys choose another, and what is printed is the portal's own line, whole.
#[test]
fn the_screen_chooser_lists_the_monitors_and_enter_prints_the_chosen_ones_line() {
    let (mut koemawm, mut painel, runtime_dir, seen) = chooser("escolher-tela-enter", TWO_MONITORS);
    let page = koemawm.until(&mut painel, &seen, "the question and the monitors", |page| {
        page.says("Um aplicativo pede para ver a sua tela. Escolha o monitor:")
            && page.find("button", "Compartilhar").is_some()
            && page.find("button", "Cancelar").is_some()
    });
    assert!(page.says("DP-1: Dell Inc. U2720Q (DP-1)"), "{}", page.dump());
    assert!(page.says("HDMI-A-1: LG Electronics 27GL (HDMI-A-1)"));
    let window = koemawm.state.space.elements().next().unwrap().geometry();
    assert!(window.size.w <= 700, "fits a narrow monitor: {window:?}");

    koemawm.type_key(&mut painel, DOWN);
    koemawm.type_key(&mut painel, ENTER);
    let (status, printed) = chooser_ended(&mut koemawm, &mut painel, &runtime_dir);
    assert!(status.success(), "{status:?}");
    assert_eq!(printed, "Monitor: HDMI-A-1 LG Electronics 27GL (HDMI-A-1)\n");
}

/// Esc, and the Cancelar button, print nothing and end with an error: nothing is shared.
#[test]
fn the_screen_chooser_prints_nothing_and_fails_when_cancelled() {
    let (mut koemawm, mut painel, runtime_dir, _seen) = chooser("escolher-tela-esc", TWO_MONITORS);
    koemawm.wait(&mut painel, Duration::from_millis(500));
    koemawm.type_key(&mut painel, ESC);
    let (status, printed) = chooser_ended(&mut koemawm, &mut painel, &runtime_dir);
    assert_eq!((status.code(), printed.as_str()), (Some(1), ""));

    let (mut koemawm, mut painel, runtime_dir, seen) = chooser("escolher-tela-cancelar", TWO_MONITORS);
    let page = koemawm.until(&mut painel, &seen, "its buttons", |page| {
        page.find("button", "Cancelar").is_some()
    });
    seen.click(page.find("button", "Cancelar").unwrap());
    let (status, printed) = chooser_ended(&mut koemawm, &mut painel, &runtime_dir);
    assert_eq!((status.code(), printed.as_str()), (Some(1), ""));
}

/// With one monitor it still asks: the window is the consent, and the Compartilhar button
/// chooses it; and with no monitor to offer it shares nothing.
#[test]
fn the_screen_chooser_asks_even_for_one_monitor_and_offers_nothing_for_none() {
    let (mut koemawm, mut painel, runtime_dir, seen) =
        chooser("escolher-tela-um", "Monitor: eDP-1 BOE 0x0BCA (eDP-1)\n");
    let page = koemawm.until(&mut painel, &seen, "the window", |page| {
        page.find("button", "Compartilhar").is_some()
    });
    assert!(painel.ended.is_none(), "it waits for the user");
    seen.click(page.find("button", "Compartilhar").unwrap());
    let (status, printed) = chooser_ended(&mut koemawm, &mut painel, &runtime_dir);
    assert!(status.success());
    assert_eq!(printed, "Monitor: eDP-1 BOE 0x0BCA (eDP-1)\n");

    // a list with no monitor: no window, and the failure
    let runtime_dir = runtime_dir_with_list("escolher-tela-nenhum", "Window: Terminal (abc)\nlixo\n");
    let out = Command::new(env!("CARGO_BIN_EXE_koema-painel"))
        .arg("--escolher-tela")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env("XDG_RUNTIME_DIR", &runtime_dir)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", runtime_dir.join("no-bus").display()),
        )
        .stdin(Stdio::from(
            std::fs::File::open(runtime_dir.join("lista")).unwrap(),
        ))
        .output()
        .unwrap();
    assert_eq!((out.status.code(), out.stdout.as_slice()), (Some(1), &b""[..]));
}

fn runtime_dir_with_list(name: &str, list: &str) -> PathBuf {
    let dir = runtime_dir(name);
    std::fs::write(dir.join("lista"), list).unwrap();
    dir
}

impl Koemawm {
    /// The Impressoras page, chosen by the search, once it has said something of CUPS.
    fn impressoras(&mut self, painel: &mut Painel, seen: &Seen, ready: &str) -> seen::Screen {
        self.go(painel, seen, "impressoras");
        self.until(painel, seen, "the Impressoras page", |page| page.says(ready))
    }
}

/// Without CUPS (nothing on the socket) the page says so, not an empty list, and the
/// search finds the page.
#[test]
fn the_impressoras_page_says_when_cups_is_not_running() {
    let (mut koemawm, mut painel, _, seen) = open_seen("impressoras-sem-cups", |_| {});
    let page = koemawm.impressoras(
        &mut painel,
        &seen,
        "O serviço de impressão (CUPS) não está rodando.",
    );
    assert!(page.says("Sistema"), "{}", page.dump());
    assert!(!page.says("Nenhuma impressora encontrada"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// The page lists the printers with their state in words and the default, the queue
/// with Cancelar, and each action asks CUPS: default (a user's own `lpoptions`), cancel, test page,
/// remove (only a queue that is not temporary), add by address; another program's job is followed.
#[test]
fn the_impressoras_page_lists_cancels_adds_and_removes() {
    let mut fake = None;
    let (mut koemawm, mut painel, config, seen) = open_seen("impressoras-fila", |runtime_dir| {
        fake = Some(private_cups::start(&runtime_dir.join("cups.sock")));
    });
    let world = fake.unwrap();
    let home = config.parent().unwrap().parent().unwrap().join("home");
    let page = koemawm.impressoras(&mut painel, &seen, "Info Sala");
    for text in [
        "Info Fundos (padrão)",
        "Pronta",
        "Pouca tinta ou toner",
        "Sem papel",
        "relatorio.pdf — Imprimindo (ana)",
    ] {
        assert!(page.says(text), "{text}\n{}", page.dump());
    }
    // a queue CUPS made by itself is not removed by hand
    assert!(button_for(&seen, &page, "Remover: Fundos").is_none());
    assert!(
        button_for(&seen, &page, "Remover: Sala").is_some(),
        "{}",
        page.dump()
    );
    assert!(
        !button_for(&seen, &page, "Tornar padrão: Fundos")
            .unwrap()
            .sensitive
    );

    // the default is the user's own: a line of ~/.cups/lpoptions
    seen.click(&button_for(&seen, &page, "Tornar padrão: Sala").unwrap());
    koemawm.until(&mut painel, &seen, "the default changed", |page| {
        page.says("Info Sala (padrão)")
    });
    assert_eq!(
        std::fs::read_to_string(home.join(".cups/lpoptions")).unwrap(),
        "Default Sala\n"
    );

    // cancel a job
    let page = koemawm.until(&mut painel, &seen, "the queue", |page| {
        button_for(&seen, page, "Cancelar: foto.png (6)").is_some()
    });
    seen.click(&button_for(&seen, &page, "Cancelar: foto.png (6)").unwrap());
    koemawm.until(&mut painel, &seen, "the job gone", |page| {
        page.says("Trabalho cancelado.") && !page.says("foto.png")
    });

    // another program's job appears by itself
    world
        .lock()
        .unwrap()
        .jobs
        .push((9, "Velha".into(), "outro.pdf".into(), 3));
    koemawm.until(&mut painel, &seen, "the other program's job", |page| {
        page.says("outro.pdf — Na fila (ana)")
    });

    // the test page
    let page = koemawm.until(&mut painel, &seen, "the buttons", |page| {
        button_for(&seen, page, "Página de teste: Velha").is_some()
    });
    seen.click(&button_for(&seen, &page, "Página de teste: Velha").unwrap());
    koemawm.until(&mut painel, &seen, "the test page sent", |page| {
        page.says("Página de teste enviada, trabalho 102")
    });

    // add by the address, then remove the one added
    koemawm.fill(
        &mut painel,
        &seen,
        "text box",
        "Endereço da impressora",
        "192.168.0.20",
    );
    let page = koemawm.until(&mut painel, &seen, "the button", |page| {
        page.find("button", "Adicionar").is_some()
    });
    seen.click(page.find("button", "Adicionar").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the printer added", |page| {
        page.says("Impressora adicionada: 192_168_0_20")
            && button_for(&seen, page, "Remover: 192_168_0_20").is_some()
    });
    seen.click(&button_for(&seen, &page, "Remover: 192_168_0_20").unwrap());
    koemawm.until(&mut painel, &seen, "the printer removed", |page| {
        page.says("Impressora removida: 192_168_0_20")
            && button_for(&seen, page, "Remover: 192_168_0_20").is_none()
    });

    // CUPS refuses the administration: said in words
    world.lock().unwrap().admin_needs_auth = true;
    let page = koemawm.until(&mut painel, &seen, "the button", |page| {
        button_for(&seen, page, "Remover: Sala").is_some()
    });
    seen.click(&button_for(&seen, &page, "Remover: Sala").unwrap());
    koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("O CUPS pede permissão de administrador para isto.")
            && button_for(&seen, page, "Remover: Sala").is_some()
    });

    // a refused add keeps what was typed (cleared only when it worked)
    koemawm.fill(
        &mut painel,
        &seen,
        "text box",
        "Endereço da impressora",
        "10.9.9.9",
    );
    let page = koemawm.until(&mut painel, &seen, "the button", |page| {
        page.find("button", "Adicionar").is_some()
    });
    seen.click(page.find("button", "Adicionar").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the refused add", |page| {
        page.says("O CUPS pede permissão de administrador para isto.")
    });
    let entry = page.find("text box", "Endereço da impressora").unwrap();
    assert_eq!(seen.text(entry), "10.9.9.9", "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// When CUPS refuses the administration (a user outside `wheel`) the page asks
/// `cups-pk-helper` on the system bus, which asks the password; polkit's no is said in words; a queue
/// `cups-browsed` keeps has no Remover.
#[test]
fn the_impressoras_page_asks_the_helper_when_cups_refuses() {
    let mut fake = None;
    let (mut koemawm, mut painel, _, seen) = open_seen("impressoras-ajudante", |runtime_dir| {
        let cups = private_cups::start(&runtime_dir.join("cups.sock"));
        {
            let mut world = cups.lock().unwrap();
            world.admin_needs_auth = true;
            world.browsed = vec!["Fundos".into()];
        }
        let bus = seen::private_bus::Bus::system(runtime_dir);
        let helper = private_cupshelper::Helper::start(&bus.address);
        fake = Some((helper, cups, bus));
    });
    let (helper, _cups, _bus) = fake.unwrap();
    let page = koemawm.impressoras(&mut painel, &seen, "Info Sala");
    assert!(
        button_for(&seen, &page, "Remover: Fundos").is_none(),
        "{}",
        page.dump()
    );
    // the remove: CUPS says no on its socket, the helper does it
    seen.click(&button_for(&seen, &page, "Remover: Sala").unwrap());
    koemawm.until(&mut painel, &seen, "the removal", |page| {
        page.says("Impressora removida: Sala")
    });
    assert_eq!(helper.script.lock().unwrap().calls, ["PrinterDelete('Sala',)"]);
    assert_eq!(helper.script.lock().unwrap().interactive, [true]);
    // the add: the three calls, and the box is cleared
    koemawm.fill(
        &mut painel,
        &seen,
        "text box",
        "Endereço da impressora",
        "192.168.0.20",
    );
    let page = koemawm.until(&mut painel, &seen, "the button", |page| {
        page.find("button", "Adicionar").is_some()
    });
    seen.click(page.find("button", "Adicionar").unwrap());
    koemawm.until(&mut painel, &seen, "the printer added", |page| {
        page.says("Impressora adicionada: 192_168_0_20")
    });
    assert_eq!(helper.script.lock().unwrap().calls.len(), 4);
    // polkit says no (the password refused, or no administrator at the prompt)
    helper.script.lock().unwrap().refused = Some("org.freedesktop.PolicyKit1.Error.NotAuthorized");
    let page = koemawm.until(&mut painel, &seen, "the button", |page| {
        button_for(&seen, page, "Remover: Velha").is_some()
    });
    seen.click(&button_for(&seen, &page, "Remover: Velha").unwrap());
    koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("O CUPS pede permissão de administrador para isto.")
    });
    assert_eq!(painel.ended, None);
}

/// The button `what` ("Remover: Sala"): its text is the first words, the rest is its description (a
/// button of a row has the same text as the others).
fn button_for(seen: &Seen, page: &seen::Screen, what: &str) -> Option<seen::Node> {
    let text = what.split(": ").next().unwrap();
    (page.all("button").into_iter())
        .find(|node| node.name == text && seen.description(node) == what)
        .cloned()
}

/// A fake `systemd-localed` on the Painel's system bus, all gone with the test.
struct FakeLocale {
    locale: private_locale1::Locale1,
    /// The session's logind, which the page ends the session through.
    logind: private_logind::Logind,
    // last: the bus outlives the service on it
    _bus: seen::private_bus::Bus,
}

fn open_locale(name: &str, lang: &str) -> (Koemawm, Painel, Seen, FakeLocale) {
    open_locale_with(name, &[format!("LANG={lang}")], "Koema")
}

/// [`open_locale`] with the service's `Locale` lines, and the `XDG_CURRENT_DESKTOP` of the Painel.
fn open_locale_with(name: &str, locale: &[String], desktop: &str) -> (Koemawm, Painel, Seen, FakeLocale) {
    let mut fake = None;
    let (koemawm, painel, _, seen) = open_seen(name, |runtime_dir| {
        std::fs::write(runtime_dir.join("desktop"), desktop).unwrap();
        let bus = seen::private_bus::Bus::system(runtime_dir);
        fake = Some(FakeLocale {
            locale: private_locale1::Locale1::start_with(&bus.address, locale.to_vec()),
            logind: private_logind::Logind::start(&bus.address),
            _bus: bus,
        });
    });
    (koemawm, painel, seen, fake.unwrap())
}

/// The Idioma page marks the language `systemd-localed` has, found by the search, and a
/// click on the other language asks `SetLocale` with only the `LANG`, allowing the password
/// prompt, then says it takes effect at the next session and offers to end this one; a refusal is
/// said and the page keeps what the service has.
#[test]
fn the_idioma_page_shows_the_language_and_changes_it() {
    let (mut koemawm, mut painel, seen, fake) = open_locale("idioma", "pt_BR.UTF-8");
    koemawm.go(&mut painel, &seen, "idioma");
    let page = koemawm.until(&mut painel, &seen, "the Idioma page", |page| {
        page.find("toggle button", "English").is_some()
    });
    assert!(
        page.find("toggle button", "Português (Brasil)").unwrap().chosen,
        "{}",
        page.dump()
    );
    assert!(!page.find("toggle button", "English").unwrap().chosen);
    assert!(!page.says("Encerrar a sessão agora"), "nothing changed yet");

    seen.click(page.find("toggle button", "English").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the change", |page| {
        page.says("Encerrar a sessão agora")
    });
    assert_eq!(fake.locale.lang(), "en_US.UTF-8");
    let script = fake.locale.script.lock().unwrap();
    assert_eq!(script.changes, [["LANG=en_US.UTF-8"]]);
    assert_eq!(script.interactive, [true]);
    drop(script);
    assert!(page.says(
        "A mudança vale a partir da próxima sessão: o login, a Barra de Tarefas e os programas abrem no novo idioma depois de sair e entrar de novo."
    ), "{}", page.dump());
    assert!(page.find("toggle button", "English").unwrap().chosen);

    // ending the session asks first: nothing reaches logind before Confirmar, and Cancelar sends none
    assert!(!page.says("Sair agora?"));
    seen.click(page.find("button", "Encerrar a sessão agora").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.says("Sair agora?")
    });
    assert!(fake.logind.acted().is_empty(), "{}", page.dump());
    seen.click(page.find("button", "Cancelar").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question gone", |page| {
        !page.says("Sair agora?") && page.find("button", "Encerrar a sessão agora").is_some()
    });
    assert!(fake.logind.acted().is_empty(), "{}", page.dump());
    // a refusal of logind is said
    fake.logind.script.lock().unwrap().refused = Some("no such session");
    seen.click(page.find("button", "Encerrar a sessão agora").unwrap());
    koemawm.until(&mut painel, &seen, "the question", |page| {
        page.says("Sair agora?")
    });
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Confirmar").is_some()
    });
    seen.click(page.find("button", "Confirmar").unwrap());
    koemawm.until(&mut painel, &seen, "the refusal of logind", |page| {
        page.says("Não foi possível encerrar a sessão. no such session")
    });
    assert_eq!(fake.logind.acted(), [("Terminate".to_owned(), false)]);
    // and Confirmar ends it, once more
    fake.logind.script.lock().unwrap().refused = None;
    let page = koemawm.until(&mut painel, &seen, "the button back", |page| {
        page.find("button", "Encerrar a sessão agora").is_some()
    });
    seen.click(page.find("button", "Encerrar a sessão agora").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the question", |page| {
        page.find("button", "Confirmar").is_some()
    });
    seen.click(page.find("button", "Confirmar").unwrap());
    koemawm.until(&mut painel, &seen, "the session ended", |_| {
        fake.logind.acted().len() == 2
    });

    fake.locale.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
    let page = koemawm.until(&mut painel, &seen, "the toggle", |page| {
        page.find("toggle button", "Português (Brasil)").is_some()
    });
    seen.click(page.find("toggle button", "Português (Brasil)").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the refusal", |page| {
        page.says("Não foi possível mudar o idioma: o sistema não autorizou.")
    });
    assert!(
        page.find("toggle button", "English").unwrap().chosen,
        "{}",
        page.dump()
    );
    assert_eq!(painel.ended, None);
}

/// Outside the Koema's session (the window mode, the developer's own) the page has
/// no button that ends the session; and an `LC_MESSAGES` the service keeps, which beats `LANG`, is
/// what the page shows and what a change overrides, while a clean file gets the `LANG` alone.
#[test]
fn the_idioma_page_follows_lc_messages_and_does_not_end_a_session_outside_koema() {
    let locale = ["LANG=en_US.UTF-8", "LC_MESSAGES=pt_BR.UTF-8", "LANGUAGE=pt_BR:pt"].map(String::from);
    let (mut koemawm, mut painel, seen, fake) = open_locale_with("idioma-lc-messages", &locale, "KDE");
    koemawm.go(&mut painel, &seen, "idioma");
    let page = koemawm.until(&mut painel, &seen, "the Idioma page", |page| {
        page.find("toggle button", "English").is_some()
    });
    // the messages are in Portuguese, whatever the LANG says
    assert!(
        page.find("toggle button", "Português (Brasil)").unwrap().chosen,
        "{}",
        page.dump()
    );
    seen.click(page.find("toggle button", "English").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the change", |page| {
        page.says(
            "A mudança vale a partir da próxima sessão: o login, a Barra de Tarefas e os programas abrem no novo idioma depois de sair e entrar de novo.",
        )
    });
    assert_eq!(
        fake.locale.script.lock().unwrap().changes,
        [[
            "LANG=en_US.UTF-8",
            "LC_MESSAGES=en_US.UTF-8",
            "LANGUAGE=en_US.UTF-8"
        ]]
    );
    assert!(
        page.find("toggle button", "English").unwrap().chosen,
        "{}",
        page.dump()
    );
    assert!(!page.says("Encerrar a sessão agora"), "{}", page.dump());
    assert!(fake.logind.acted().is_empty());
}

/// A service with no `LANG` at all says so in words, not with an empty text.
#[test]
fn the_idioma_page_says_so_when_the_system_has_no_language() {
    let (mut koemawm, mut painel, seen, _fake) = open_locale_with("idioma-no-lang", &[], "Koema");
    koemawm.go(&mut painel, &seen, "idioma");
    koemawm.until(&mut painel, &seen, "the words", |page| {
        page.says("O sistema não tem idioma definido: usa o padrão (C).")
    });
}

/// The folder with the English catalogues of every program, built by `scripts/po.sh mo` from
/// `po/en.po` (the way the packages build them), for the Painel to be started with.
fn english_locale() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locale");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    let built = Command::new(script)
        .arg("mo")
        .arg(&dir)
        .output()
        .expect("scripts/po.sh runs (GNU gettext)");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    dir
}

/// The Painel started in `en_US.UTF-8` with the English catalogue shows its pages in
/// English, none of the Portuguese, and its search finds a page by the English name. It needs the
/// `en_US.UTF-8` locale (glibc ignores `LANGUAGE` in `C.UTF-8`): the Arch container generates it
/// (scripts/arch.Dockerfile).
#[test]
fn the_painel_in_english_names_its_pages_and_finds_them_by_the_english_name() {
    assert!(
        String::from_utf8_lossy(&Command::new("locale").arg("-a").output().unwrap().stdout)
            .contains("en_US.utf8"),
        "this machine has no en_US.UTF-8 locale: generate it (locale-gen), as scripts/arch.Dockerfile does"
    );
    let locale = english_locale();
    let (mut koemawm, mut painel, _, seen) = open_seen("english", |runtime_dir| {
        std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
    });
    let page = koemawm.until(&mut painel, &seen, "the pages in English", |page| {
        page.find("search box", "Search for an option").is_some()
            && page.find("list item", "Taskbar").is_some()
    });
    for portuguese in ["Barra de Tarefas", "Sistema", "Buscar uma opção"] {
        assert!(
            !page.says(portuguese),
            "{portuguese:?} is still shown:\n{}",
            page.dump()
        );
    }
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.focus_on(&mut painel, &seen, "Search for an option");
    koemawm.type_text(&mut painel, "language");
    koemawm.type_key(&mut painel, ENTER);
    let page = koemawm.until(&mut painel, &seen, "the Language page", |page| {
        page.find("toggle button", "English").is_some()
    });
    assert!(page.says("Language") && page.says("System"), "{}", page.dump());
}

/// The Painel started in a Spanish locale with the Spanish catalogue shows its pages in
/// Spanish, none of the Portuguese or English, and its search finds the Apariencia page by a word
/// only Spanish has. glibc ignores `LANGUAGE` in `C.UTF-8`, so it needs a Spanish UTF-8 locale
/// generated on the machine (the Arch container has `es_MX.UTF-8`, scripts/arch.Dockerfile); on a
/// machine without one the test says so and skips, but in the container (`KOEMA_ARCH_CONTAINER`,
/// set by scripts/check-arch.sh) it fails.
#[test]
fn the_painel_in_spanish_names_its_pages_and_finds_them() {
    let all =
        String::from_utf8_lossy(&Command::new("locale").arg("-a").output().unwrap().stdout).into_owned();
    let Some(lc_all) = ["es_MX.utf8", "es_ES.utf8", "es_AR.utf8"]
        .into_iter()
        .find(|name| all.lines().any(|line| line == *name))
    else {
        // check-arch.sh sets this: a missing locale there is a broken image, not a machine to skip
        assert!(
            std::env::var_os("KOEMA_ARCH_CONTAINER").is_none(),
            "the Arch container has no Spanish UTF-8 locale (scripts/arch.Dockerfile)"
        );
        eprintln!(
            "SKIPPED: this machine has no Spanish UTF-8 locale (locale -a); generate es_MX.UTF-8 (locale-gen) to run it"
        );
        return;
    };
    let locale = english_locale();
    let (mut koemawm, mut painel, _, seen) = open_seen("spanish", |runtime_dir| {
        std::fs::write(runtime_dir.join("english-locale"), locale.display().to_string()).unwrap();
        std::fs::write(runtime_dir.join("locale-lc-all"), lc_all).unwrap();
    });
    let page = koemawm.until(&mut painel, &seen, "the pages in Spanish", |page| {
        page.find("search box", "Buscar una opción").is_some()
            && page.find("list item", "Barra de tareas").is_some()
    });
    for other in [
        "Barra de Tarefas",
        "Buscar uma opção",
        "Taskbar",
        "Search for an option",
    ] {
        assert!(!page.says(other), "{other:?} is still shown:\n{}", page.dump());
    }
    koemawm.chord(&mut painel, &[CTRL, F]);
    koemawm.focus_on(&mut painel, &seen, "Buscar una opción");
    // a word only Spanish has: "idioma" and "Sistema" are the same in Portuguese
    koemawm.type_text(&mut painel, "apariencia");
    koemawm.type_key(&mut painel, ENTER);
    let page = koemawm.until(&mut painel, &seen, "the Apariencia page", |page| {
        page.find("toggle button", "Oscuro").is_some()
    });
    assert!(page.says("Apariencia"), "{}", page.dump());
    for portuguese in ["Aparência", "Escuro"] {
        assert!(
            !page.says(portuguese),
            "{portuguese:?} is still shown:\n{}",
            page.dump()
        );
    }
}

/// The Idioma page offers three languages; Español writes `es_MX.UTF-8` from another
/// language, and on a system already in an `es_*` (es_AR) it is the current one and choosing it
/// changes nothing.
#[test]
fn the_idioma_page_offers_spanish_and_keeps_any_spanish_the_system_has() {
    let (mut koemawm, mut painel, seen, fake) = open_locale("idioma-es", "pt_BR.UTF-8");
    koemawm.go(&mut painel, &seen, "idioma");
    let page = koemawm.until(&mut painel, &seen, "the Idioma page", |page| {
        page.find("toggle button", "Español").is_some()
    });
    assert!(page.find("toggle button", "English").is_some());
    assert!(!page.find("toggle button", "Español").unwrap().chosen);
    seen.click(page.find("toggle button", "Español").unwrap());
    let page = koemawm.until(&mut painel, &seen, "the change", |page| {
        page.says("Encerrar a sessão agora")
    });
    assert_eq!(fake.locale.script.lock().unwrap().changes, [["LANG=es_MX.UTF-8"]]);
    assert!(page.find("toggle button", "Español").unwrap().chosen);
    drop((koemawm, painel, seen, fake));

    let (mut koemawm, mut painel, seen, fake) = open_locale("idioma-es-ar", "es_AR.UTF-8");
    koemawm.go(&mut painel, &seen, "idioma");
    let page = koemawm.until(&mut painel, &seen, "the Idioma page", |page| {
        page.find("toggle button", "Español")
            .is_some_and(|button| button.chosen)
    });
    assert!(page.says("Español"), "{}", page.dump());
    // choosing the current one: nothing is asked, nothing is said
    seen.click(page.find("toggle button", "Español").unwrap());
    std::thread::sleep(std::time::Duration::from_millis(500));
    let page = koemawm.until(&mut painel, &seen, "the page still", |page| {
        page.find("toggle button", "Español").is_some()
    });
    assert!(!page.says("Encerrar a sessão agora"));
    assert!(fake.locale.script.lock().unwrap().changes.is_empty());
    assert_eq!(fake.locale.lang(), "es_AR.UTF-8");
    drop((koemawm, painel, seen, fake));

    // any pt_* is the Português option, as any es_* is Español
    let (mut koemawm, mut painel, seen, fake) = open_locale("idioma-pt-pt", "pt_PT.UTF-8");
    koemawm.go(&mut painel, &seen, "idioma");
    let page = koemawm.until(&mut painel, &seen, "the Idioma page", |page| {
        page.find("toggle button", "Português (Brasil)")
            .is_some_and(|button| button.chosen)
    });
    seen.click(page.find("toggle button", "Português (Brasil)").unwrap());
    std::thread::sleep(std::time::Duration::from_millis(500));
    koemawm.until(&mut painel, &seen, "the page still", |page| {
        page.find("toggle button", "Español").is_some()
    });
    assert!(fake.locale.script.lock().unwrap().changes.is_empty());
    assert_eq!(fake.locale.lang(), "pt_PT.UTF-8");
}
