//! The real lock screen against a headless Koema Comp running in the test thread, driven by the
//! keyboard alone and seen through its accessibility tree (AT-SPI), as the login screen's tests
//! do. The screen is `examples/fake_lock.rs`: the lock screen with a FAKE check (`certa123`
//! unlocks), because nothing here may ask this machine's PAM about a real account, and the lock
//! screen never touches the compositor of this machine: its Wayland connection is the end of a
//! socket pair that Koema Comp, in this test, holds the other end of (`WAYLAND_SOCKET`), and its
//! environment is cleared before the few variables it needs are set. The real `koema-lock`
//! binary is never run by a test.

use std::{
    os::{
        fd::OwnedFd,
        unix::{fs::DirBuilderExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use koema_comp::{ClientState, State};
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::wayland_server::Display,
    utils::Transform,
};

#[allow(dead_code)]
#[path = "../../koema-painel/tests/seen/mod.rs"]
mod seen;
use seen::{Screen, Seen, private_bus::Bus};
#[allow(dead_code)]
#[path = "../../koema-shell/tests/camera/mod.rs"]
mod camera;
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_accounts/mod.rs"]
mod private_accounts;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;

/// Generous: a cold GTK start on a loaded machine can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);
const TITLE: &str = "Tela bloqueada";
const PASSWORD: &str = "certa123";

// evdev codes
const ESC: u32 = 1;
const ENTER: u32 = 28;

struct KoemaComp {
    display: Display<State>,
    state: State,
    outputs: Vec<Output>,
    millis: u32,
    turns: u32,
    /// What draws the monitors: a locked session is told `locked` once each monitor drew a frame
    /// of it, which Koema Comp's own loop does and this one does here.
    cameras: Vec<(Output, camera::Screen)>,
    /// The loop of a test that has Koema Comp start the lock screen and count the idle times.
    _event_loop: Option<smithay::reexports::calloop::EventLoop<'static, State>>,
}

fn headless_output(state: &mut State, number: u32) -> Output {
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: number.to_string(),
    };
    let mode = Mode {
        size: (1280, 800).into(),
        refresh: 60_000,
    };
    state.add_output(format!("headless-{number}"), properties, mode, Transform::Normal)
}

impl KoemaComp {
    fn new() -> Self {
        let display = Display::<State>::new().unwrap();
        let mut state = State::new(&display.handle());
        let output = headless_output(&mut state, 1);
        Self {
            display,
            state,
            outputs: vec![output],
            millis: 0,
            turns: 0,
            cameras: Vec::new(),
            _event_loop: None,
        }
    }

    /// One turn of Koema Comp's loop, each a drawn frame.
    fn turn(&mut self) {
        self.state.dispatch_clients(&mut self.display).unwrap();
        self.state.after_dispatch();
        // once a second in the real session: the lock screen reaped
        self.state.tick_session(Instant::now());
        self.turns += 1;
        if self.state.is_locked() && self.turns.is_multiple_of(10) {
            let first = self.cameras.is_empty();
            for output in &self.outputs {
                // only the monitors there are when the lock is asked: one that comes later has no lock to confirm
                if first {
                    self.cameras.push((output.clone(), camera::Screen::new(output)));
                }
            }
            for (_, screen) in &mut self.cameras {
                screen.frame(&mut self.state, false);
            }
        }
        for output in &self.outputs {
            self.state.send_frame_callbacks(output, true, Instant::now());
        }
        self.display.flush_clients().unwrap();
    }

    fn type_key(&mut self, evdev_code: u32) {
        // xkb keycodes are evdev codes + 8
        for state in [KeyState::Pressed, KeyState::Released] {
            self.millis += 100;
            let time = InputTime::from_millis(self.millis);
            self.state.key(Keycode::new(evdev_code + 8), state, time);
            self.wait_a_moment();
        }
    }

    fn wait_a_moment(&mut self) {
        let until = Instant::now() + Duration::from_millis(20);
        while Instant::now() < until {
            self.turn();
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Lower-case letters and digits.
    /// Keys pressed in order and let go in the opposite one.
    fn chord(&mut self, keys: &[u32]) {
        for (state, keys) in [
            (KeyState::Pressed, keys.to_vec()),
            (KeyState::Released, keys.iter().rev().copied().collect()),
        ] {
            for key in keys {
                self.millis += 100;
                self.state
                    .key(Keycode::new(key + 8), state, InputTime::from_millis(self.millis));
                self.wait_a_moment();
            }
        }
    }

    fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            let code = match letter {
                digit if digit.is_ascii_digit() => {
                    let digit = digit.to_digit(10).unwrap();
                    if digit == 0 { 11 } else { 1 + digit }
                }
                letter => {
                    let (row, first) = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
                        .into_iter()
                        .find(|(row, _)| row.contains(letter))
                        .expect("a lower-case letter");
                    first + row.find(letter).unwrap() as u32
                }
            };
            self.type_key(code);
        }
    }
}

/// A lock screen process, its Wayland connection a socket pair end of the test's Koema Comp.
struct LockScreen {
    child: Child,
    ended: Option<ExitStatus>,
    log: PathBuf,
}

impl LockScreen {
    fn poll(&mut self) {
        if self.ended.is_none() {
            self.ended = self.child.try_wait().unwrap();
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for LockScreen {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The test's own folders and fakes: nothing of this machine's compositor, PAM, accounts or
/// home is touched.
struct Session {
    runtime_dir: PathBuf,
    koema_comp: KoemaComp,
    /// The lock screens started, the last one the one that is looked at.
    screens: Vec<LockScreen>,
    seen: Seen,
    _accounts: private_accounts::Accounts,
    _system: Bus,
    started: u32,
}

fn runtime_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-lock-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    dir
}

fn own_uid() -> u32 {
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").unwrap())
}

/// Where Cargo put `examples/fake_lock`: in an `examples` folder of one of the folders above this
/// test (the target dir's layout differs between configurations).
fn fake_lock() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let found = exe
        .ancestors()
        .map(|folder| folder.join("examples/fake_lock"))
        .find(|path| path.is_file());
    found.unwrap_or_else(|| {
        panic!(
            "examples/fake_lock is not built above {}: `cargo test -p koema-lock` builds it, or `cargo build -p koema-lock --examples`",
            exe.display()
        )
    })
}

impl Session {
    /// A headless Koema Comp and the lock screen's surroundings, without a lock screen yet, with
    /// `shell_toml` for its configuration: the Tema chosen there is claro ou escuro.
    fn new(name: &str, shell_toml: &str) -> Self {
        let runtime_dir = runtime_dir(name);
        let config = runtime_dir.join("config/koema");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("shell.toml"), shell_toml).unwrap();
        let system = Bus::system(&runtime_dir);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = private_accounts::Accounts::start(
            &system.address,
            own_uid(),
            "maria",
            "Maria Souza",
            false,
            &icons,
        );
        Self {
            seen: Seen::start(&format!("lock-{name}")),
            koema_comp: KoemaComp::new(),
            runtime_dir,
            screens: Vec::new(),
            _accounts: accounts,
            _system: system,
            started: 0,
        }
    }

    /// Starts a lock screen on its own connection to Koema Comp.
    fn start_screen(&mut self) {
        self.started += 1;
        let (server_end, client_end) = UnixStream::pair().unwrap();
        self.koema_comp
            .state
            .display_handle
            .insert_client(
                server_end,
                Arc::new(ClientState {
                    is_locker: true,
                    ..ClientState::default()
                }),
            )
            .unwrap();
        let dir = &self.runtime_dir;
        let log = dir.join(format!("lock-{}.log", self.started));
        // an empty environment: not this machine's WAYLAND_DISPLAY, session bus, home or config
        let mut command = Command::new(fake_lock());
        command
            .env_clear()
            .env("WAYLAND_SOCKET", "0")
            .envs(self.environment());
        command
            .stdin(Stdio::from(OwnedFd::from(client_end)))
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).unwrap());
        self.screens.push(LockScreen {
            child: command.spawn().unwrap(),
            ended: None,
            log,
        });
    }

    /// What the lock screen runs with, besides the connection to Koema Comp.
    fn environment(&self) -> Vec<(&'static str, String)> {
        let dir = &self.runtime_dir;
        let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
        let path = |path: PathBuf| path.display().to_string();
        vec![
            ("GSK_RENDERER", "cairo".into()),
            ("XDG_RUNTIME_DIR", path(dir.clone())),
            ("XDG_DATA_DIRS", "/usr/share".into()),
            ("XDG_DATA_HOME", path(dir.join("data"))),
            ("XDG_CONFIG_HOME", path(dir.join("config"))),
            ("XDG_CACHE_HOME", path(cache)),
            ("HOME", path(dir.join("home"))),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}", dir.join("no-bus").display()),
            ),
            ("DBUS_SYSTEM_BUS_ADDRESS", seen::private_bus::system_address(dir)),
            ("LC_ALL", "C.UTF-8".into()),
            ("GTK_A11Y", "atspi".into()),
            ("AT_SPI_BUS_ADDRESS", self.seen.address().to_string()),
            ("GSETTINGS_BACKEND", "memory".into()),
        ]
    }

    /// Hands Koema Comp the program to start as the lock screen: `fake_lock` with the environment
    /// of [`Self::start_screen`] and none of this machine's, started by Koema Comp as it starts the
    /// real one, with the connection it makes (`WAYLAND_SOCKET`). The shortcut Alt + F9 asks for
    /// the lock, and the idle times run on a loop of the test's.
    fn koema_comp_starts_the_lock_screen(&mut self) {
        let quoted = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let mut script = String::from("#!/bin/sh\nexec env -i WAYLAND_SOCKET=\"$WAYLAND_SOCKET\"");
        for (name, value) in self.environment() {
            script += &format!(" {name}={}", quoted(&value));
        }
        let log = self.runtime_dir.join("lock-by-koema-comp.log");
        let fake = fake_lock().display().to_string();
        script += &format!(" {} 2>>{}\n", quoted(&fake), quoted(&log.display().to_string()));
        let program = self.runtime_dir.join("lock-by-koema-comp.sh");
        executable_file::write_executable(&program, script);
        let koema_comp = &mut self.koema_comp;
        let event_loop = smithay::reexports::calloop::EventLoop::<State>::try_new().unwrap();
        koema_comp.state.set_loop_handle(event_loop.handle());
        koema_comp._event_loop = Some(event_loop);
        koema_comp.state.set_locker(Some(program));
        let config = self.runtime_dir.join("koema-comp-config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("koema-comp.toml"), "[shortcuts]\nlock = \"Mod+F9\"\n").unwrap();
        koema_comp.state.load_config(&config);
    }

    fn screen(&mut self) -> &mut LockScreen {
        self.screens.last_mut().unwrap()
    }

    /// Runs Koema Comp until `done` holds, failing after [`TIMEOUT`] with `what` and the log.
    fn run_until<T>(&mut self, what: &str, mut done: impl FnMut(&Self) -> Option<T>) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(found) = done(self) {
                return found;
            }
            self.koema_comp.turn();
            for screen in &mut self.screens {
                screen.poll();
            }
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}; locked {}, the screen {:?}, {} windows, what it shows:\n{}\nits log:\n{}",
                self.koema_comp.state.is_locked(),
                self.screens.last().map(|s| s.ended),
                self.windows_shown(),
                self.seen.screen().dump(),
                self.screens.last().map(LockScreen::log).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }

    /// What the lock windows show (every one of them, in the tree's order).
    fn windows(&self) -> Screen {
        self.seen.screen()
    }

    fn windows_shown(&self) -> usize {
        let screen = self.windows();
        screen
            .nodes()
            .iter()
            .filter(|node| node.role == "window" && node.name == TITLE)
            .count()
    }

    /// The session is locked and `count` windows are up with the keyboard in a password field.
    fn locked_with(&mut self, count: usize) {
        self.run_until(&format!("locked, with {count} windows"), |s| {
            let (l, w, f) = (
                s.koema_comp.state.is_locked(),
                s.windows_shown(),
                field(&s.windows()).is_some(),
            );
            (l && w == count && f).then_some(())
        });
    }

    fn says(&mut self, text: &str) {
        self.run_until(&format!("the screen to say {text:?}"), |s| {
            said(&s.windows(), text).then_some(())
        });
    }

    /// Types `text` in the field and waits for it to hold that many characters.
    fn type_into(&mut self, text: &str) {
        let entry = self.run_until("the field with the keyboard", |s| field(&s.windows()));
        self.koema_comp.type_text(text);
        let count = text.chars().count();
        self.run_until("the text typed", |s| {
            (s.seen.text(&entry).chars().count() == count).then_some(())
        });
    }

    fn field_text(&self) -> String {
        field(&self.windows())
            .map(|entry| self.seen.text(&entry))
            .unwrap_or_default()
    }

    /// Nothing a screen reader is told, and nothing of the log, says `word`.
    fn never_said(&self, word: &str) {
        let screen = self.windows();
        assert!(!screen.dump().contains(word), "{}", screen.dump());
        for node in screen.nodes() {
            assert!(!self.seen.description(node).contains(word), "{node:?}");
        }
        let log = self.screens.last().unwrap().log();
        assert!(!log.contains(word), "{log}");
    }

    /// The lock screen ends with exit status 0 and the session is unlocked.
    fn unlocks(&mut self) {
        self.run_until("the session unlocked and the screen ended", |s| {
            (!s.koema_comp.state.is_locked() && s.screens.last().unwrap().ended.is_some()).then_some(())
        });
        let screen = self.screens.last().unwrap();
        assert_eq!(screen.ended.unwrap().code(), Some(0), "{}", screen.log());
    }
}

/// The password field with the keyboard, once it is usable.
fn field(screen: &Screen) -> Option<seen::Node> {
    (screen.nodes().iter())
        .find(|node| {
            node.name == "Senha"
                && node.role != "label"
                && node.role != "button"
                && node.focused
                && node.sensitive
        })
        .cloned()
}

/// Whether a label of the screen says `text`.
fn said(screen: &Screen, text: &str) -> bool {
    (screen.nodes().iter()).any(|node| node.role == "label" && node.name.contains(text))
}

// ---- the tests ----

#[test]
fn the_session_locks_a_wrong_password_keeps_it_locked_and_the_right_one_unlocks_with_exit_0() {
    let mut s = Session::new("senhas", "");
    s.start_screen();
    s.locked_with(1);
    // the account's name, from AccountsService, and the clock
    s.says("Maria Souza");
    assert!(
        s.windows()
            .nodes()
            .iter()
            .any(|node| node.role == "label" && node.name.contains(':'))
    );

    // the wrong one: said in Portuguese, the field emptied, still locked
    s.type_into("errada");
    s.never_said("errada");
    s.koema_comp.type_key(ENTER);
    s.says("Senha incorreta.");
    s.locked_with(1);
    assert_eq!(s.field_text(), "");
    assert!(s.koema_comp.state.is_locked());

    // what the PAM of a locked account says, in the login screen's words
    s.type_into("travada");
    s.koema_comp.type_key(ENTER);
    s.says("A conta está travada por 3 tentativas de senha erradas.");
    s.says("Faltam 15 minutos para destravar.");
    assert!(s.koema_comp.state.is_locked());

    // Escape clears the field
    s.locked_with(1);
    s.type_into("abc");
    s.koema_comp.type_key(ESC);
    s.run_until("the field cleared", |s| (s.field_text().is_empty()).then_some(()));
    assert!(s.koema_comp.state.is_locked());

    // the right one
    s.type_into(PASSWORD);
    s.never_said(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.unlocks();
    s.never_said(PASSWORD);
}

#[test]
fn a_monitor_plugged_in_while_locked_gets_its_own_lock_window() {
    let mut s = Session::new("monitor", "");
    s.start_screen();
    s.locked_with(1);
    let second = headless_output(&mut s.koema_comp.state, 2);
    s.koema_comp.outputs.push(second);
    // Koema Comp and the accessibility queries share this thread: the screen answers neither while it
    // waits for Koema Comp to answer it about the new monitor, so Koema Comp runs alone a while
    for _ in 0..60 {
        s.koema_comp.wait_a_moment();
    }
    s.locked_with(2);
    assert!(s.koema_comp.state.is_locked());
    s.type_into(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.unlocks();
}

#[test]
fn a_killed_lock_screen_leaves_the_session_locked_and_a_new_one_locks_and_unlocks_again() {
    let mut s = Session::new("morto", "");
    s.start_screen();
    s.locked_with(1);
    s.screen().child.kill().unwrap();
    s.run_until("the screen dead", |s| s.screens[0].ended.map(|_| ()));
    s.koema_comp.wait_a_moment();
    // black and locked, nothing of the session
    assert!(s.koema_comp.state.is_locked());
    for _ in 0..50 {
        s.koema_comp.wait_a_moment();
    }
    assert!(s.koema_comp.state.is_locked());

    s.start_screen();
    s.run_until("the new lock screen up", |s| {
        (s.windows_shown() == 1 && field(&s.windows()).is_some()).then_some(())
    });
    s.type_into(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.unlocks();
}

#[test]
fn a_second_lock_screen_is_refused_in_one_line_and_leaves_the_first_one_alone() {
    let mut s = Session::new("dois", "");
    s.start_screen();
    s.locked_with(1);
    s.start_screen();
    s.run_until("the second one ended", |s| s.screens[1].ended.map(|_| ()));
    let second = &s.screens[1];
    assert_eq!(second.ended.unwrap().code(), Some(1), "{}", second.log());
    let log = second.log();
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("não foi possível bloquear a sessão"), "{log}");
    assert!(s.koema_comp.state.is_locked());
    // the first one still works
    assert!(s.screens[0].ended.is_none());
    s.screens.pop();
    s.type_into(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.run_until("unlocked", |s| {
        (!s.koema_comp.state.is_locked() && s.screens[0].ended.is_some()).then_some(())
    });
    assert_eq!(
        s.screens[0].ended.unwrap().code(),
        Some(0),
        "{}",
        s.screens[0].log()
    );
}

/// Not compared: pictures of the lock screen in both Temas, as it comes up and after a refusal.
/// Run with the folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_lock_screen() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (scheme, look) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        let mut s = Session::new(&format!("fotos-{scheme}"), look);
        s.start_screen();
        s.locked_with(1);
        s.says("Maria Souza");
        for _ in 0..40 {
            s.koema_comp.wait_a_moment();
        }
        let output = s.koema_comp.outputs[0].clone();
        camera.take(&mut s.koema_comp.state, &output, &format!("bloqueio-{scheme}"));
        s.type_into("travada");
        s.koema_comp.type_key(ENTER);
        s.says("Faltam 15 minutos para destravar.");
        for _ in 0..20 {
            s.koema_comp.wait_a_moment();
        }
        camera.take(
            &mut s.koema_comp.state,
            &output,
            &format!("bloqueio-{scheme}-erro"),
        );
    }
}

/// Alt + F9, the lock shortcut of these tests, makes Koema Comp start the lock
/// screen itself, on a connection it made and marked, and the session is locked by it.
#[test]
fn the_lock_shortcut_makes_koema_comp_start_the_lock_screen_and_the_right_password_unlocks() {
    let mut s = Session::new("atalho", "");
    s.koema_comp_starts_the_lock_screen();
    assert!(s.koema_comp.state.can_lock());
    assert!(!s.koema_comp.state.is_locked());
    s.koema_comp.chord(&[56, 67]);
    s.locked_with(1);
    assert!(s.koema_comp.state.locker_pid().is_some());
    // once is enough: a second press while it lives starts no other
    let pid = s.koema_comp.state.locker_pid();
    s.koema_comp.chord(&[56, 67]);
    assert_eq!(s.koema_comp.state.locker_pid(), pid);
    s.type_into(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.run_until("the session unlocked and the screen gone", |s| {
        (!s.koema_comp.state.is_locked() && s.koema_comp.state.locker_pid().is_none()).then_some(())
    });
}

/// The lock screen died: the session stays locked and black, and the
/// shortcut starts another, which unlocks.
#[test]
fn a_dead_lock_screen_is_replaced_by_the_shortcut() {
    let mut s = Session::new("substituta", "");
    s.koema_comp_starts_the_lock_screen();
    s.koema_comp.chord(&[56, 67]);
    s.locked_with(1);
    let pid = s
        .koema_comp
        .state
        .locker_pid()
        .expect("the lock screen Koema Comp started");
    // the process Koema Comp started, and no other
    let status = Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    s.run_until("the dead lock screen reaped", |s| {
        s.koema_comp.state.locker_pid().is_none().then_some(())
    });
    assert!(
        s.koema_comp.state.is_locked(),
        "a dead lock screen leaves the session locked"
    );

    s.koema_comp.chord(&[56, 67]);
    s.run_until("another lock screen", |s| {
        s.koema_comp.state.locker_pid().is_some().then_some(())
    });
    s.locked_with(1);
    s.type_into(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.run_until("the session unlocked", |s| {
        (!s.koema_comp.state.is_locked()).then_some(())
    });
}

/// The idle time locks the session by starting the lock screen, with the
/// monitors off, which come on at the first touch.
#[test]
fn the_idle_time_starts_the_lock_screen_and_the_monitors_go_off() {
    let mut s = Session::new("ociosa", "");
    s.koema_comp_starts_the_lock_screen();
    s.koema_comp
        .state
        .tick_session(Instant::now() + Duration::from_secs(301));
    s.locked_with(1);
    assert!(s.koema_comp.state.monitors_off());
    s.type_into(PASSWORD);
    s.koema_comp.type_key(ENTER);
    s.run_until("the session unlocked", |s| {
        (!s.koema_comp.state.is_locked()).then_some(())
    });
}
