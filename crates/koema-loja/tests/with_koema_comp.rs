//! The real Loja against a headless Koema Comp running in the test thread, as the Painel's tests
//! do: driven by the keyboard, read on the accessibility bus. The Loja gets no `WAYLAND_DISPLAY`,
//! `DISPLAY` or session bus; the catalogue is the made-up one of `fixture`, written in the test's
//! own folder, its PackageKit is the fake on the test's own system bus, and the folder of
//! configuration, caches and data are the test's: nothing of this machine's (its catalogue, its
//! pacman, its PackageKit, its home) is read, and nothing is installed.

use std::{
    os::{fd::OwnedFd, unix::{fs::DirBuilderExt, net::UnixStream}},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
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

mod appimages;
mod aur;
mod fixture;
mod flatpak;
mod flatpak_world;
mod installing;
mod parental;
mod pictures;
mod reviews;
#[allow(dead_code)]
mod server;


#[allow(dead_code)]
#[path = "../../koema-painel/tests/seen/mod.rs"]
mod seen;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_accounts/mod.rs"]
mod private_accounts;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_packagekit/mod.rs"]
mod private_packagekit;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/camera/mod.rs"]
mod camera;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;
#[allow(dead_code)]
mod private_notifications;

use seen::Seen;

/// Generous: a cold GTK start on a loaded machine can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);

// evdev codes
const ESC: u32 = 1;
const BACKSPACE: u32 = 14;
const TAB: u32 = 15;
const CTRL: u32 = 29;
const F: u32 = 33;
const SHIFT: u32 = 42;
const ALT: u32 = 56;
const ENTER: u32 = 28;
const SPACE: u32 = 57;
const UP: u32 = 103;
const LEFT: u32 = 105;
const RIGHT: u32 = 106;
const DOWN: u32 = 108;
const HOME: u32 = 102;
const F4: u32 = 62;

pub struct KoemaComp {
    display: Display<State>,
    state: State,
    outputs: Vec<Output>,
    millis: u32,
}

impl KoemaComp {
    fn new(size: (i32, i32)) -> Self {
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
            size: size.into(),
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

    /// One turn of Koema Comp's loop, each a drawn frame, so the Loja keeps committing.
    fn turn(&mut self, loja: &mut Loja) {
        loja.poll();
        self.state.dispatch_clients(&mut self.display).unwrap();
        self.state.after_dispatch();
        for output in &self.outputs {
            self.state.send_frame_callbacks(output, true, Instant::now());
        }
        self.display.flush_clients().unwrap();
    }

    fn run_until(&mut self, loja: &mut Loja, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !done(self) {
            self.turn(loja);
            assert!(
                Instant::now() < deadline && loja.ended.is_none(),
                "{what}: not within {TIMEOUT:?}; Loja {:?}, its log:\n{}",
                loja.ended,
                std::fs::read_to_string(&loja.log).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn time(&mut self) -> InputTime {
        self.millis += 100;
        InputTime::from_millis(self.millis)
    }

    fn type_key(&mut self, loja: &mut Loja, code: u32) {
        self.chord(loja, &[code]);
    }

    fn chord(&mut self, loja: &mut Loja, codes: &[u32]) {
        let down = codes.iter().map(|code| (Keycode::new(code + 8), KeyState::Pressed));
        let up = codes.iter().rev().map(|code| (Keycode::new(code + 8), KeyState::Released));
        for (keycode, state) in down.chain(up).collect::<Vec<_>>() {
            let time = self.time();
            self.state.key(keycode, state, time);
            self.wait(loja, Duration::from_millis(20));
        }
    }

    fn wait(&mut self, loja: &mut Loja, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.turn(loja);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Types lower-case letters, digits, spaces, dots, slashes and hyphens of a US keyboard.
    fn type_text(&mut self, loja: &mut Loja, text: &str) {
        for letter in text.chars() {
            match letter {
                ' ' => self.type_key(loja, SPACE),
                '.' => self.type_key(loja, 52),
                '-' => self.type_key(loja, 12),
                digit if digit.is_ascii_digit() => {
                    let n = digit.to_digit(10).unwrap();
                    self.type_key(loja, if n == 0 { 11 } else { 1 + n });
                }
                letter => {
                    let (row, first) = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
                        .into_iter()
                        .find(|(row, _)| row.contains(letter))
                        .expect("a lower-case letter");
                    self.type_key(loja, first + row.find(letter).unwrap() as u32);
                }
            }
        }
    }

    fn a_window_has_the_keyboard(&self) -> bool {
        matches!(
            self.state.seat.get_keyboard().unwrap().current_focus(),
            Some(koema_comp::focus::KeyboardFocusTarget::Window(_))
        )
    }

    /// The window maximised, then the monitor `width` wide, which a maximised window follows.
    fn narrow(&mut self, loja: &mut Loja, width: i32) {
        self.chord(loja, &[ALT, UP]);
        self.run_until(loja, "Alt+Up maximises", |k| {
            k.state.focused_window().is_some_and(|window| window.is_maximized())
        });
        let output = self.outputs[0].clone();
        self.state.resize_output(&output, (width, 1080).into());
        self.run_until(loja, "the window as narrow as the monitor", |k| {
            k.state.space.elements().next().is_some_and(|window| window.geometry().size.w <= width)
        });
    }

    /// What the Loja shows, read while Koema Comp runs.
    fn read(&mut self, loja: &mut Loja, seen: &Seen) -> seen::Screen {
        thread::scope(|scope| {
            let reading = scope.spawn(|| seen.screen());
            while !reading.is_finished() {
                self.turn(loja);
                thread::sleep(Duration::from_millis(5));
            }
            reading.join().unwrap()
        })
    }

    /// Runs Koema Comp until the Loja shows what `done` wants on two readings in a row, and gives it.
    fn until(&mut self, loja: &mut Loja, seen: &Seen, what: &str, done: impl Fn(&seen::Screen) -> bool) -> seen::Screen {
        let deadline = Instant::now() + TIMEOUT;
        for tries in 1.. {
            self.wait(loja, Duration::from_millis(200));
            let screen = self.read(loja, seen);
            if done(&screen) {
                let again = self.read(loja, seen);
                if again.dump() == screen.dump() && done(&again) {
                    return again;
                }
            }
            assert!(
                Instant::now() < deadline || tries < 3,
                "{what}: never shown, in\n{}",
                screen.dump()
            );
        }
        unreachable!()
    }
}

/// A counter of the connections made to a port of this machine: what a page that must not use the
/// network is held to. Zero is the answer. It keeps each connection open, answering nothing, and
/// sees which the Loja then closes.
pub struct Counter {
    pub port: u16,
    count: Arc<AtomicUsize>,
    closed: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Counter {
    pub fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let (count, closed, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (counted, ended, stopped) = (count.clone(), closed.clone(), stop.clone());
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let mut held: Vec<Option<std::net::TcpStream>> = Vec::new();
            while !stopped.load(Ordering::SeqCst) {
                if let Ok((stream, _)) = listener.accept() {
                    stream.set_nonblocking(true).unwrap();
                    held.push(Some(stream));
                    counted.fetch_add(1, Ordering::SeqCst);
                }
                for slot in held.iter_mut() {
                    let Some(stream) = slot else { continue };
                    let gone = match std::io::Read::read(stream, &mut [0u8; 4096]) {
                        Ok(0) => true,
                        Ok(_) => false,
                        Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
                    };
                    if gone {
                        *slot = None;
                        ended.fetch_add(1, Ordering::SeqCst);
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        Self { port, count, closed, stop }
    }

    /// How many connections were made.
    pub fn connections(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// How many of them the other end has closed.
    pub fn closed(&self) -> usize {
        self.closed.load(Ordering::SeqCst)
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// The real Loja, started by the test and ended with it.
pub struct Loja {
    child: Child,
    ended: Option<ExitStatus>,
    log: PathBuf,
}

impl Loja {
    fn poll(&mut self) {
        if self.ended.is_none() {
            self.ended = self.child.try_wait().unwrap();
        }
    }
}

impl Drop for Loja {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a test wants of the world the Loja opens in.
#[derive(Clone)]
pub struct Setup {
    /// The process's locale: Portuguese, whose decimal mark is the comma, unless a test says.
    pub locale: &'static str,
    /// The language of the texts, with the catalogues built from `po/` (`en`, `es`); none, the
    /// Portuguese of the source.
    pub language: Option<&'static str>,
    /// The monitor.
    pub size: (i32, i32),
    /// The packages the fake PackageKit has; `None`, no PackageKit on the bus.
    pub packages: Option<Vec<private_packagekit::Package>>,
    /// The apps that try to reach the counter's port.
    pub trap_port: Option<u16>,
    /// An app whose picture is over `https` on a port nothing listens on.
    pub refused_port: Option<u16>,
    /// A catalogue at all.
    pub catalogue: bool,
    /// The files of the configuration folder.
    pub files: Vec<(&'static str, &'static str)>,
    /// The screenshots are in the cache, as if fetched.
    pub cached_screenshots: bool,
    /// `GSK_RENDERER` for the process, when a test wants one (the machine's default without).
    pub renderer: Option<&'static str>,
    /// A catalogue of this folder in place of the made-up one (a measurement run by hand).
    pub catalogue_dir: Option<PathBuf>,
    /// A session bus, with a fake notification service on it: the Loja is then the unique
    /// application it is, and says by notification how a request ended.
    pub session: bool,
    /// The menu entries of the apps this test can open, by file name: the line of its `Exec=`.
    pub entries: Vec<(&'static str, &'static str)>,
    /// What the metapackage `koemaos` needs, installed: protected, as the system's.
    pub protected: Vec<&'static str>,
    /// The made-up Flatpak (its helper is a script of the test; see `flatpak_world`).
    pub flatpak: flatpak_world::FlatSetup,
    /// The session is the live one of the image: it shows and does not install.
    pub live: bool,
    /// How long `open` waits once the window has the keyboard (a measurement sets it to nothing).
    pub settle: Duration,
    /// The Loja's command line: what a double click or the extension hands over.
    pub args: Vec<String>,
    /// The `host:port` of the test's own server, the only place the AppImages' network may go.
    pub door: Option<String>,
    /// The menu entries of browsers this test has installed (file names); the machine's are never seen.
    pub browsers: Vec<&'static str>,
    /// More variables for the Loja's process (the AUR's test server, the live session).
    pub extra_env: Vec<(&'static str, String)>,
    /// The session's account in a made-up AccountsService on the system bus; none, no service.
    pub account: Option<parental::Account>,
    /// The catalogue has the two apps of the Controle parental (`fixture::Options::parental`).
    pub parental_apps: bool,
    /// The screenshots of this many apps are big pictures (a measurement of the memory).
    pub big_screenshots: Option<usize>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            locale: "pt_BR.UTF-8",
            language: None,
            size: (1920, 1080),
            packages: Some(default_packages()),
            trap_port: None,
            refused_port: None,
            catalogue: true,
            files: Vec::new(),
            cached_screenshots: true,
            catalogue_dir: None,
            renderer: None,
            session: false,
            entries: Vec::new(),
            protected: Vec::new(),
            flatpak: Default::default(),
            live: false,
            settle: Duration::from_secs(2),
            args: Vec::new(),
            door: None,
            browsers: Vec::new(),
            extra_env: Vec::new(),
            account: None,
            parental_apps: false,
            big_screenshots: None,
        }
    }
}

/// Apps installed (the first of the project's list too, so that the Destaques skip it, and one of
/// the KoemaOS's own repository), one available, and packages with no entry in the catalogue.
pub fn default_packages() -> Vec<private_packagekit::Package> {
    use private_packagekit::Package;
    let list = koema_loja::destaques_list();
    vec![
        Package::listed(&list[0], "1.0-1", 1_000_000, true),
        Package::listed("compilador-facil", "5.1-1", 80_000_000, false),
        Package::listed("cantiga", "1.4.2-1", 48_000_000, true),
        Package::listed_in("fotolab-aurora", "3.0.1-2", 220_000_000, true, "koema"),
        Package::listed("cofre", "0.9-1", 6_500_000, true),
        Package::listed("escritorio-lagoa", "7.2-1", 410_000_000, true),
        Package::listed("git", "2.50.0-1", 30_000_000, true),
        Package::listed("htop", "3.4.1-1", 400_000, false),
        Package::listed("htop-extras", "1.0-1", 90_000, false),
    ]
}

/// What a test holds on to besides the Loja and Koema Comp: the bus and the fake PackageKit, gone
/// with it.
pub struct World {
    pub seen: Seen,
    pub packagekit: Option<private_packagekit::Packagekit>,
    pub accounts: Option<private_accounts::Accounts>,
    pub notifications: Option<private_notifications::Notifications>,
    /// Where the stub of `koema-painel` notes the arguments it was started with.
    pub painel_args: PathBuf,
    /// Where the menu entries' programs write when they are started.
    pub opened: PathBuf,
    pub session_bus: Option<seen::private_bus::Bus>,
    pub config: PathBuf,
    /// The made-up Flatpak's folder: its helper's files and `calls.log`.
    pub flat: PathBuf,
    pub runtime_dir: PathBuf,
    // last: the bus outlives the service on it
    pub system_bus: seen::private_bus::Bus,
}

fn runtime_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-loja-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    dir
}

/// The stub of the root helper: notes its call in `calls`, waits while `hold-password` is there
/// (the password window; deaf to signals with `deaf`, as root's process is once the password was
/// right), exits 126 if `refuse-password` is (the window closed), says `start`, wants the `go`, and
/// waits for `release` (pacman running), then exits with the code in `exit`.
fn aur_helper_script(dir: &Path) -> String {
    let d = dir.display();
    format!(
        "#!/bin/sh\nd='{d}'\n[ -f \"$d/deaf\" ] && trap '' TERM\nprintf '%s\\n' \"$*\" >> \"$d/calls\"\ntouch \"$d/waiting\"\n\
         while [ -f \"$d/hold-password\" ]; do sleep 0.1; done\nrm -f \"$d/waiting\"\n\
         [ -f \"$d/refuse-password\" ] && exit 126\necho start\nread -r answer\n[ \"$answer\" = go ] || exit 10\ntouch \"$d/running\"\necho '> installing'\n\
         while [ ! -f \"$d/release\" ]; do sleep 0.1; done\nrm -f \"$d/release\" \"$d/running\"\necho '> done'\n\
         exit $(cat \"$d/exit\" 2>/dev/null || echo 0)\n"
    )
}

/// The stub of `pacman -U --print`: lists the packages of the files it is given, by their names, then
/// what a test put in `plan-extra`; fails with the code in `plan-exit`.
fn aur_pacman_script(dir: &Path) -> String {
    let d = dir.display();
    format!(
        "#!/bin/sh\nd='{d}'\nfor f; do case $f in *.pkg.tar.*) b=${{f##*/}}; b=${{b%.pkg.tar.*}}; b=${{b%-*}}; r=${{b##*-}}; b=${{b%-*}}; v=${{b##*-}}; echo \"${{b%-*}} $v-$r\";; esac; done\n\
         cat \"$d/plan-extra\" 2>/dev/null\nexit $(cat \"$d/plan-exit\" 2>/dev/null || echo 0)\n"
    )
}

/// The Loja open, with the keyboard on its window.
pub fn open(name: &str, setup: &Setup) -> (KoemaComp, Loja, World) {
    // the locales the tests start the Loja in: this machine has them, or the test says so
    let have = String::from_utf8_lossy(&Command::new("locale").arg("-a").output().unwrap().stdout).to_lowercase();
    assert!(have.contains(&setup.locale.to_lowercase().replace("utf-8", "utf8")), "this machine has no {} locale: generate it", setup.locale);
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    for (file, text) in &setup.files {
        std::fs::write(config.join(file), text).unwrap();
    }
    let catalog = setup.catalogue_dir.clone().unwrap_or_else(|| runtime_dir.join("swcatalog"));
    if setup.catalogue && setup.catalogue_dir.is_none() {
        // the apps of the project's list that the catalogue has: the first of it, whatever it holds
        let destaques = koema_loja::destaques_list().into_iter().take(8).collect();
        fixture::write(&catalog, &fixture::Options { trap_port: setup.trap_port, refused_port: setup.refused_port, destaques, parental: setup.parental_apps });
    }
    let cache = runtime_dir.join("cache");
    let flat = flatpak_world::build(&runtime_dir, &cache, &catalog, &setup.flatpak);
    if setup.cached_screenshots {
        fixture::cache_screenshots(&cache);
        if let Some(apps) = setup.big_screenshots {
            fixture::cache_big_screenshots(&cache, apps);
        }
    }
    let bus = seen::private_bus::Bus::system(&runtime_dir);
    let packagekit = setup.packages.clone().map(|packages| {
        let fake = private_packagekit::Packagekit::start(&bus.address, vec![]);
        let mut script = fake.script.lock().unwrap();
        script.packages = packages;
        if !setup.protected.is_empty() {
            script.packages.push(private_packagekit::Package::listed("koemaos", "1.0-1", 1_000, true));
            script.depends.insert("koemaos".to_owned(), setup.protected.iter().map(|name| (*name).to_owned()).collect());
        }
        drop(script);
        fake
    });
    let accounts = setup.account.as_ref().map(|account| account.start(&bus.address, &runtime_dir));
    // the files outside the Loja's own that it reads: pacman's configuration and the kernels
    std::fs::write(runtime_dir.join("pacman.conf"), "[options]\nHoldPkg = pacman glibc\n").unwrap();
    std::fs::create_dir_all(runtime_dir.join("modules/6.1.0")).unwrap();
    std::fs::write(runtime_dir.join("modules/6.1.0/vmlinuz"), "").unwrap();
    // `koema-painel` is a stub that notes how it was started; the menu entries start a stub too
    let (painel_args, opened) = (runtime_dir.join("painel.args"), runtime_dir.join("opened"));
    std::fs::create_dir_all(runtime_dir.join("bin")).unwrap();
    executable_file::write_executable(
        runtime_dir.join("bin/koema-painel"),
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", painel_args.display()),
    );
    std::fs::create_dir_all(runtime_dir.join("data/applications")).unwrap();
    executable_file::write_executable(
        runtime_dir.join("bin/abrir-app"),
        format!("#!/bin/sh\necho opened >> '{}'\n", opened.display()),
    );
    // what the AppImages' menu entries start, and what "Abrir" of a browser starts: stubs that note it
    executable_file::write_executable(
        runtime_dir.join("bin/koema-appimage-abrir"),
        format!("#!/bin/sh\necho \"abrir $@\" >> '{}'\n", opened.display()),
    );
    executable_file::write_executable(
        runtime_dir.join("bin/abrir-navegador"),
        format!("#!/bin/sh\necho \"navegador $@\" >> '{}'\n", opened.display()),
    );
    // the AUR's root helper (what `pkexec` would run) and the `pacman` of its plan are stubs that note
    // what they were given; `aur-ajudante/` is where a test drives them (see tests/aur/mod.rs)
    std::fs::create_dir_all(runtime_dir.join("aur-ajudante")).unwrap();
    executable_file::write_executable(runtime_dir.join("bin/aur-ajudante"), aur_helper_script(&runtime_dir.join("aur-ajudante")));
    executable_file::write_executable(runtime_dir.join("bin/aur-pacman"), aur_pacman_script(&runtime_dir.join("aur-ajudante")));
    for file in &setup.browsers {
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Navegador {file}\nExec={} %U\n",
            runtime_dir.join("bin/abrir-navegador").display()
        );
        std::fs::write(runtime_dir.join("data/applications").join(file), entry).unwrap();
    }
    for (file, name) in &setup.entries {
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec={}\n",
            runtime_dir.join("bin/abrir-app").display()
        );
        std::fs::write(runtime_dir.join("data/applications").join(file), entry).unwrap();
    }
    let (session_bus, notifications) = match setup.session {
        true => {
            let bus = seen::private_bus::Bus::session(&runtime_dir);
            let notifications = private_notifications::Notifications::start(&bus.address);
            (Some(bus), Some(notifications))
        }
        false => (None, None),
    };
    let log = runtime_dir.join("loja.log");
    let mut koema_comp = KoemaComp::new(setup.size);
    koema_comp.state.window_mode = true;
    let mut loja = start_loja(&mut koema_comp, &runtime_dir, &catalog, &cache, &log, &seen, setup);
    koema_comp.run_until(&mut loja, "the Loja's window with the keyboard", |k| k.a_window_has_the_keyboard());
    koema_comp.wait(&mut loja, setup.settle);
    let world = World {
        seen,
        packagekit,
        accounts,
        notifications,
        painel_args,
        opened,
        session_bus,
        config,
        flat,
        runtime_dir,
        system_bus: bus,
    };
    (koema_comp, loja, world)
}

/// The catalogues of `po/`, built once for the English and Spanish tests.
fn locales() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locale");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/po.sh");
    let built = Command::new(script).arg("mo").arg(&dir).output().expect("scripts/po.sh runs (GNU gettext)");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    dir
}

fn start_loja(koema_comp: &mut KoemaComp, runtime_dir: &Path, catalog: &Path, cache: &Path, log: &Path, seen: &Seen, setup: &Setup) -> Loja {
    let (server_end, client_end) = UnixStream::pair().unwrap();
    koema_comp
        .state
        .display_handle
        .insert_client(server_end, Arc::new(ClientState::default()))
        .unwrap();
    let mut args: Vec<String> = ["WAYLAND_DISPLAY", "DISPLAY", "GDK_BACKEND", "GSK_RENDERER", "KOEMA_COMP_SOCKET"]
        .iter()
        .flat_map(|var| ["-u".to_owned(), var.to_string()])
        .collect();
    if let Some(renderer) = setup.renderer {
        args.push(format!("GSK_RENDERER={renderer}"));
    }
    let home = runtime_dir.join("home");
    for (name, value) in [
        ("WAYLAND_SOCKET", "0".to_owned()),
        ("XDG_RUNTIME_DIR", runtime_dir.display().to_string()),
        // an address that leads nowhere: never the user's session bus
        ("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", runtime_dir.join("no-bus").display())),
        // nor the machine's system bus: this folder's, which the test starts
        ("DBUS_SYSTEM_BUS_ADDRESS", seen::private_bus::system_address(runtime_dir)),
        ("XDG_CONFIG_HOME", runtime_dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", runtime_dir.join("data").display().to_string()),
        ("XDG_CONFIG_DIRS", runtime_dir.join("config-dirs").display().to_string()),
        ("HOME", home.display().to_string()),
        ("XDG_CACHE_HOME", cache.display().to_string()),
        ("XDG_STATE_HOME", home.join(".local/state").display().to_string()),
        ("LC_ALL", setup.locale.to_owned()),
        ("GTK_A11Y", "atspi".to_owned()),
        ("AT_SPI_BUS_ADDRESS", seen.address().to_owned()),
        ("GSETTINGS_BACKEND", "memory".to_owned()),
        ("XDG_CURRENT_DESKTOP", "Koema".to_owned()),
        ("KOEMA_LOJA_CATALOGO", catalog.display().to_string()),
        // the Flatpak the Loja finds is the test's script, never this machine's; its exports are
        // where the menu entries of what it installs appear
        ("KOEMA_LOJA_FLATPAK_AJUDANTE", runtime_dir.join("flat/helper").display().to_string()),
        ("KOEMA_LOJA_FLATPAK_DADOS", runtime_dir.join("flat/var-app").display().to_string()),
        ("XDG_DATA_DIRS", format!("{}:/usr/local/share:/usr/share", runtime_dir.join("flat/exports/share").display())),
        ("KOEMA_LIVE_SESSION", runtime_dir.join(if setup.live { "live" } else { "not-live" }).display().to_string()),
        ("KOEMA_LOJA_REDE_LOCAL", setup.door.clone().unwrap_or_else(|| "1".to_owned())),
        // the browsers are looked for here only: never in this machine's menu
        ("KOEMA_LOJA_APLICATIVOS", runtime_dir.join("data").display().to_string()),
        ("KOEMA_LOJA_PACMAN_CONF", runtime_dir.join("pacman.conf").display().to_string()),
        ("KOEMA_LOJA_AUR_AJUDANTE", runtime_dir.join("bin/aur-ajudante").display().to_string()),
        ("KOEMA_LOJA_AUR_PACMAN", runtime_dir.join("bin/aur-pacman").display().to_string()),
        ("KOEMA_LOJA_MODULOS", runtime_dir.join("modules").display().to_string()),
        // the stub of the Painel comes first: no test starts the machine's
        ("PATH", format!("{}:{}", runtime_dir.join("bin").display(), std::env::var("PATH").unwrap_or_default())),
    ] {
        args.push(format!("{name}={value}"));
    }
    if let Some(stats) = &setup.flatpak.stats {
        args.push(format!("KOEMA_LOJA_FLATHUB_LOCAL={stats}"));
    }
    if setup.live {
        std::fs::create_dir_all(runtime_dir.join("live")).unwrap();
    }
    // last: what a test names wins over the same variable above
    for (name, value) in &setup.extra_env {
        args.push(format!("{name}={value}"));
    }
    // the catalogue's own texts are Portuguese in the fixture; the interface's, in the language
    // of the catalogues built from `po/`, when the test says
    if let Some(language) = setup.language {
        args.push(format!("LANGUAGE={language}"));
        args.push(format!("KOEMA_LOCALE_DIR={}", locales().display()));
    }
    args.extend(["sh".to_owned(), "-c".to_owned(), r#"log="$1"; shift; exec "$0" "$@" 2>"$log""#.to_owned()]);
    args.push(env!("CARGO_BIN_EXE_koema-loja").to_owned());
    args.push(log.display().to_string());
    args.extend(setup.args.iter().cloned());
    let child = Command::new("env")
        .args(args)
        .stdin(Stdio::from(OwnedFd::from(client_end)))
        .spawn()
        .unwrap();
    Loja {
        child,
        ended: None,
        log: log.to_owned(),
    }
}

/// The names of the labels of `screen` that hold `part`.
fn labels_with<'a>(screen: &'a seen::Screen, part: &str) -> Vec<&'a str> {
    screen.names("label").into_iter().filter(|name| name.contains(part)).collect()
}

/// The names of the cards under the heading `title`, up to the next heading.
fn cards_under<'a>(screen: &'a seen::Screen, title: &str) -> Vec<&'a str> {
    let nodes = screen.nodes();
    let Some(start) = nodes.iter().position(|n| n.role == "heading" && n.name == title) else {
        return Vec::new();
    };
    nodes[start + 1..]
        .iter()
        .take_while(|n| n.role != "heading")
        .filter(|n| n.role == "grid cell")
        .map(|n| n.name.as_str())
        .collect()
}

/// Everything the fake PackageKit was asked is something that reads.
fn only_reads(fake: &private_packagekit::Packagekit) {
    let asked: Vec<String> = fake.asked().into_iter().map(|a| a.method).collect();
    for method in &asked {
        assert!(
            ["SetHints", "GetPackages", "SearchNames", "GetDetails", "DependsOn", "SearchFiles"].contains(&method.as_str()),
            "the Loja asked PackageKit to {method}: {asked:?}"
        );
    }
}

#[test]
fn the_inicio_shows_three_destaques_not_installed_yet_and_a_row_for_each_category() {
    let (mut koema_comp, mut loja, world) = open("inicio", &Setup::default());
    let screen = koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some() && s.says("Cantiga"));
    let sections = screen.names("list item");
    for category in ["Início", "Instalados", "Áudio e vídeo", "Jogos", "Utilitários", "Configurações"] {
        assert!(sections.contains(&category), "{category} in {sections:?}");
    }
    // Instalados is not a category: it comes before their group
    assert!(sections.iter().position(|n| *n == "Instalados") < sections.iter().position(|n| *n == "Áudio e vídeo"));
    // the first of the list is installed (see `default_packages`): the next three are the Destaques
        let expected: Vec<&str> = (1..4).map(fixture::invented).collect();
    let mut shown = cards_under(&screen, "Destaques");
    shown.sort();
    let mut expected_sorted = expected.clone();
    expected_sorted.sort();
    assert_eq!(shown, expected_sorted, "{}", screen.dump());
    // no label said three times and no button inside a card: the whole card is the button
    assert!(!screen.says("DESTAQUE") && screen.find("button", "Ver aplicativo").is_none());
    assert!(screen.find("button", "Ver tudo").is_some());
    assert_eq!(loja.ended, None);
}

/// How many times the Loja's main thread has woken up.
fn wakes(loja: &Loja) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{}/status", loja.child.id())).unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"));
    line.unwrap().trim().parse().unwrap()
}

#[test]
fn a_still_inicio_sleeps() {
    let (mut koema_comp, mut loja, world) = open("parada", &Setup::default());
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    // out of the search, whose cursor blinks
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.chord(&mut loja, &[SHIFT, TAB]);
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let before = wakes(&loja);
    koema_comp.wait(&mut loja, Duration::from_secs(4));
    let woken = wakes(&loja) - before;
    assert!(woken < 40, "woke up {woken} times in 4 s");
}

#[test]
fn a_destaque_opens_its_page_from_the_keyboard() {
    let (mut koema_comp, mut loja, world) = open("destaque", &Setup::default());
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    // from the search the first stop is the first Destaque: the whole card
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.until(&mut loja, &world.seen, "the keyboard on a Destaque", |s| s.find("grid cell", fixture::invented(1)).is_some_and(|c| c.focused));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", fixture::invented(1)).is_some());
}

#[test]
fn the_keyboard_goes_from_the_search_to_a_result_to_the_page_and_back() {
    let (mut koema_comp, mut loja, world) = open("teclado", &Setup::default());
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.until(&mut loja, &world.seen, "the search has the keyboard", |s| {
        s.find("search box", "Buscar aplicativos").is_some_and(|search| search.focused)
    });
    // a typo: `Cantga` for Cantiga
    koema_comp.type_text(&mut loja, "cantga");
    let results = koema_comp.until(&mut loja, &world.seen, "the results", |s| s.says("Resultados para «cantga»"));
    assert!(results.find("list item", "Cantiga").is_some(), "{}", results.dump());
    // Down from the search to the first result, Enter opens it
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.until(&mut loja, &world.seen, "the keyboard on the first result", |s| {
        s.find("list item", "Cantiga").is_some_and(|row| row.focused)
    });
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the app's page", |s| s.says("Informações"));
    assert!(page.find("heading", "Cantiga").is_some(), "{}", page.dump());
    for text in ["Toca a sua música", "Sobre este aplicativo", "Licença", "GPL-3.0+", "Novidades"] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // what PackageKit says of the installed package; the button works
    let page = koema_comp.until(&mut loja, &world.seen, "the version", |s| s.says("1.4.2-1") && s.says("144,0\u{a0}MB"));
    let page = koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    assert!(page.find("button", "Remover").is_some_and(|button| button.sensitive), "{}", page.dump());
    assert!(!page.says("ainda não estão ligados"));
    // Esc: back to the results, then to the Início
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the results again", |s| s.says("Resultados para «cantga»"));
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the Início again", |s| s.says("Início") && s.says("Cantiga") && !s.says("Resultados para «cantga»"));
    assert_eq!(loja.ended, None);
    only_reads(world.packagekit.as_ref().unwrap());
}

#[test]
fn a_package_with_no_entry_in_the_catalogue_is_found_in_other_packages() {
    let (mut koema_comp, mut loja, world) = open("outros", &Setup::default());
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "htop");
    let screen = koema_comp.until(&mut loja, &world.seen, "the other packages", |s| {
        s.says("Outros pacotes") && s.says("htop") && s.says("3.4.1-1")
    });
    // no app of the catalogue is called that, and the package's row opens its page
    assert!(screen.find("list item", "htop").is_some_and(|row| row.sensitive), "{}", screen.dump());
    assert!(screen.find("heading", "htop").is_none());
    let fake = world.packagekit.as_ref().unwrap();
    assert_eq!(fake.asked_of("SearchNames")[0].values, ["htop"]);
    only_reads(fake);
    // the query follows the typing
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, BACKSPACE);
    koema_comp.until(&mut loja, &world.seen, "the other packages again", |s| s.says("Resultados para «hto»"));
}

#[test]
fn a_text_of_the_catalogue_is_never_markup_and_the_network_is_asked_only_by_the_page_that_needs_it() {
    let counter = Counter::start();
    let setup = Setup { trap_port: Some(counter.port), cached_screenshots: false, ..Setup::default() };
    let (mut koema_comp, mut loja, world) = open("armadilha", &setup);
    // a Loja just opened asked for nothing
    assert_eq!(counter.connections(), 0);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "armadilha");
    let results = koema_comp.until(&mut loja, &world.seen, "the two traps", |s| {
        s.find("list item", "Armadilha Http").is_some() && s.find("list item", "Armadilha Https").is_some()
    });
    // the summary has no markup
    assert!(results.says("Uma captura pela porta aberta"), "{}", results.dump());
    assert_eq!(counter.connections(), 0, "results are no reason to ask");
    // the page of the app whose picture is over `http`: its text is plain, nothing is asked
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Informações"));
    assert!(page.says("Veja este link e negrito aqui."), "{}", page.dump());
    assert!(labels_with(&page, "<").is_empty() && labels_with(&page, "http://").is_empty(), "{}", page.dump());
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert_eq!(counter.connections(), 0, "an `http` address is never asked for");
    assert!(page.find("button", "Abrir o site").is_some());
    // the page of the app whose picture is over `https`: asked for now, by this page alone
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the results", |s| s.says("Resultados para «armadilha»"));
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the second page", |s| s.says("Informações") && s.find("heading", "Armadilha Https").is_some());
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let asked = counter.connections();
    assert!(asked >= 1, "the counter hears a connection when there is one");
    // the picture is being waited for: the connection is open and the Loja has not given up
    assert_eq!(counter.closed(), 0, "the page waits for its picture");
    // leaving the page stops what it asked: the Loja closes its end
    koema_comp.type_key(&mut loja, ESC);
    let deadline = Instant::now() + Duration::from_secs(5);
    while counter.closed() < asked && Instant::now() < deadline {
        koema_comp.wait(&mut loja, Duration::from_millis(100));
    }
    assert!(counter.closed() >= asked, "the connection is closed when the page is left");
    let after_leaving = counter.connections();
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert_eq!(counter.connections(), after_leaving, "nothing is asked for after the page is left");
    assert_eq!(loja.ended, None);
}

#[test]
fn the_app_of_a_package_with_others_says_so_and_what_the_catalogue_lacks_is_said() {
    let (mut koema_comp, mut loja, world) = open("pacote", &Setup::default());
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "planilhando");
    koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", "Planilhando").is_some());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Informações"));
    let together = labels_with(&page, "Vem junto com");
    assert_eq!(together.len(), 1, "{}", page.dump());
    assert!(together[0].contains("Apresenta") && together[0].contains("Texto Livre"), "{together:?}");
    // an app with no licence and no picture
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "paleta");
    koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", "Paleta").is_some());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Informações"));
    assert_eq!(page.holding("group", "Licença").names("label"), ["Licença", "não informada"], "{}", page.dump());
    assert!(page.all("picture").is_empty());
}

#[test]
fn instalados_lists_the_installed_apps_with_their_sizes_and_sorts_them() {
    let (mut koema_comp, mut loja, world) = open("instalados", &Setup::default());
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the sizes", |s| s.says("144,0\u{a0}MB") && s.says("Ocupam 2,1\u{a0}GB no total"));
    assert!(page.says("7 aplicativos"), "{}", page.dump());
    // by name, then by size
    // the rows of the list come after the twelve sections and Configurações
    let order = |page: &seen::Screen| page.names("list item").into_iter().skip(13).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(order(&page), ["Apresenta", "Cantiga", "Cofre", fixture::invented(0), "Fotolab Aurora", "Planilhando", "Texto Livre"]);
    // the apps of one package say it once: the others say whom they come with, and the total adds up
    assert!(page.says("junto com Apresenta"), "{}", page.dump());
    seen_click(&world, &page, "toggle button", "Tamanho");
    let page = koema_comp.until(&mut loja, &world.seen, "sorted by size", |s| order(s).first().is_some_and(|first| first == "Apresenta") && order(s).last().is_some_and(|last| last == fixture::invented(0)));
    assert_eq!(order(&page).len(), 7);
    only_reads(world.packagekit.as_ref().unwrap());
}

fn seen_click(world: &World, screen: &seen::Screen, role: &str, name: &str) {
    world.seen.click(screen.find(role, name).unwrap_or_else(|| panic!("{role} {name}: {}", screen.dump())));
}

#[test]
fn the_switches_of_configuracoes_only_write_store_toml_one_key_at_a_time() {
    let file = "# a note of mine\n[sources]\nflatpak = false\n";
    let (mut koema_comp, mut loja, world) = open("configuracoes", &Setup { files: vec![("store.toml", file)], ..Setup::default() });
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.says("Fontes") && s.says("AUR"));
    for text in ["Flatpak", "AppImage", "Atualizar os AppImages pelo Painel de Configurações", "Repositórios"] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // the warning of the AUR, and the three sources off, the Painel's switch out of reach
    assert!(!labels_with(&page, "Cuidado: qualquer pessoa pode publicar no AUR").is_empty());
    let switches = page.all("switch");
    assert_eq!(switches.len(), 4, "{}", page.dump());
    assert!(switches.iter().all(|s| !s.chosen));
    assert!(page.find("switch", "Atualizar os AppImages pelo Painel de Configurações").is_some_and(|s| !s.sensitive));
    let store = world.config.join("store.toml");
    assert_eq!(std::fs::read_to_string(&store).unwrap(), file);
    // AppImage on: its file key, the Painel's switch within reach
    seen_click(&world, &page, "switch", "AppImage");
    let page = koema_comp.until(&mut loja, &world.seen, "AppImage on", |s| {
        s.find("switch", "AppImage").is_some_and(|s| s.chosen)
            && s.find("switch", "Atualizar os AppImages pelo Painel de Configurações").is_some_and(|s| s.sensitive)
    });
    // turning the AppImages on says what they are; the answer puts the page back within reach
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("button", "Entendi").is_some());
    seen_click(&world, &card, "button", "Entendi");
    let page = koema_comp.until(&mut loja, &world.seen, "the page again", |s| {
        s.find("button", "Entendi").is_none() && s.find("switch", "Atualizar os AppImages pelo Painel de Configurações").is_some_and(|s| s.sensitive)
    });
    seen_click(&world, &page, "switch", "Atualizar os AppImages pelo Painel de Configurações");
    koema_comp.run_until(&mut loja, "the file", |_| {
        let text = std::fs::read_to_string(&store).unwrap();
        text.contains("update_in_painel = true") && text.contains("appimage = true")
    });
    let text = std::fs::read_to_string(&store).unwrap();
    assert!(text.contains("# a note of mine") && text.contains("flatpak = false"), "{text}");
    // the AppImage off puts its key out of the file
    let page = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &page, "switch", "AppImage");
    koema_comp.run_until(&mut loja, "the key leaves", |_| !std::fs::read_to_string(&store).unwrap().contains("appimage ="));
    assert_eq!(loja.ended, None);
}

#[test]
fn without_a_catalogue_or_without_packagekit_each_page_says_what_happened() {
    let (mut koema_comp, mut loja, world) = open("sem-catalogo", &Setup { catalogue: false, packages: None, ..Setup::default() });
    let page = koema_comp.until(&mut loja, &world.seen, "the notice", |s| s.says("A lista de aplicativos não está neste computador"));
    assert!(!labels_with(&page, "archlinux-appstream-data").is_empty());
    // Configurações does not need the catalogue
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.says("Fontes"));
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("sem-pk", &Setup { packages: None, ..Setup::default() });
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the notice", |s| s.says("O serviço de pacotes do sistema não respondeu"));
    assert!(!labels_with(&page, "Feche e abra a Loja de novo").is_empty());
    // the catalogue is still there
    pictures::section(&mut koema_comp, &mut loja, &world, "Início");
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.says("Cantiga"));
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zzzz");
    let page = koema_comp.until(&mut loja, &world.seen, "no result", |s| s.says("Não achei nenhum aplicativo assim"));
    assert!(!labels_with(&page, "Confira se está escrito certo").is_empty());
    // and the other packages say why there are none
    koema_comp.until(&mut loja, &world.seen, "the other packages", |s| !labels_with(s, "serviço de pacotes do sistema não respondeu").is_empty());
}

#[test]
fn a_narrow_window_folds_the_sidebar_to_its_icons() {
    let (mut koema_comp, mut loja, world) = open("estreita", &Setup::default());
    let wide = koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.says("Cantiga"));
    assert!(wide.says("Imagens e desenho"));
    koema_comp.narrow(&mut loja, 600);
    let narrow = koema_comp.until(&mut loja, &world.seen, "the sidebar folded", |s| !s.says("Imagens e desenho"));
    // the names stay for the screen reader
    assert!(narrow.find("list item", "Imagens e desenho").is_some(), "{}", narrow.dump());
    assert!(narrow.find("search box", "Buscar aplicativos").is_some());
    // never half a card: as many whole Destaques as fit, one at least
    let shown = cards_under(&narrow, "Destaques").len();
    assert!((1..=2).contains(&shown), "{shown}: {}", narrow.dump());
}

/// By hand, against the catalogue of this machine, read and never written: how long the window
/// takes to be shown and then to fill. `KOEMA_LOJA_REAL` names the folder.
#[test]
#[ignore = "a measurement by hand"]
fn measure_the_window_with_the_real_catalogue() {
    let Some(dir) = std::env::var_os("KOEMA_LOJA_REAL") else {
        return;
    };
    let start = Instant::now();
    let seen = Seen::start("medida");
    let runtime_dir = runtime_dir("medida");
    std::fs::create_dir_all(runtime_dir.join("config/koema")).unwrap();
    let log = runtime_dir.join("loja.log");
    let mut koema_comp = KoemaComp::new((1920, 1080));
    koema_comp.state.window_mode = true;
    let catalog = PathBuf::from(dir);
    let mut loja = start_loja(&mut koema_comp, &runtime_dir, &catalog, &runtime_dir.join("cache"), &log, &seen, &Setup::default());
    koema_comp.run_until(&mut loja, "the window", |k| k.a_window_has_the_keyboard());
    let shown = start.elapsed();
    // the window with the catalogue read: the first sidebar row of a category
    let mut screen = koema_comp.read(&mut loja, &seen);
    while screen.find("list item", "Áudio e vídeo").is_none() && screen.find("list item", "Audio and video").is_none() && screen.all("list item").len() < 8 {
        koema_comp.wait(&mut loja, Duration::from_millis(50));
        screen = koema_comp.read(&mut loja, &seen);
        assert!(start.elapsed() < Duration::from_secs(60), "{}", screen.dump());
    }
    eprintln!("MEASURE window shown after {shown:?}, filled after {:?} ({} sidebar rows)", start.elapsed(), screen.all("list item").len());
}

#[test]
fn a_picture_that_does_not_come_says_so_and_what_to_do() {
    // a port nothing listens on: the connection is refused
    let refused = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let counter = Counter::start();
    let setup = Setup { trap_port: Some(counter.port), refused_port: Some(refused), cached_screenshots: false, ..Setup::default() };
    let (mut koema_comp, mut loja, world) = open("sem-rede", &setup);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "recusada");
    koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", "Armadilha Recusada").is_some());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the notice", |s| {
        s.says("Não consegui trazer as fotos agora. Confira a conexão com a internet.")
    });
    // the rest of the page is there
    assert!(page.says("Informações") && page.find("heading", "Armadilha Recusada").is_some());
}

#[test]
fn the_page_says_which_repository_the_package_comes_from() {
    let (mut koema_comp, mut loja, world) = open("fonte", &Setup::default());
    for (query, name, badge) in [("fotolab", "Fotolab Aurora", "Do KoemaOS"), ("cantiga", "Cantiga", "Do Arch"), ("compilador", "Compilador Fácil", "Do Arch")] {
        koema_comp.chord(&mut loja, &[CTRL, F]);
        koema_comp.type_text(&mut loja, query);
        koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", name).is_some());
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.type_key(&mut loja, ENTER);
        let page = koema_comp.until(&mut loja, &world.seen, "the repository", |s| s.find("heading", name).is_some() && s.says(badge));
        assert!(!page.says("Repositórios do KoemaOS"));
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.type_key(&mut loja, ESC);
    }
}

#[test]
fn the_interface_is_in_english_and_in_spanish_when_the_session_is() {
    for (language, destaques, settings) in [("en", "Highlights", "Settings"), ("es", "Destacadas", "Configuración")] {
        let (mut koema_comp, mut loja, world) = open(&format!("idioma-{language}"), &Setup { locale: "en_US.UTF-8", language: Some(language), ..Setup::default() });
        let screen = koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", destaques).is_some());
        assert!(screen.find("list item", settings).is_some(), "{}", screen.dump());
        assert!(!screen.says("Categorias") && screen.find("heading", "Destaques").is_none());
    }
}

/// The memory the process `pid` holds in RAM, in KB (`VmRSS`).
fn rss_kb(pid: u32) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    status.lines().find_map(|line| line.strip_prefix("VmRSS:")?.trim().strip_suffix("kB")?.trim().parse().ok()).unwrap()
}

/// The proportional memory of the process `pid` in KB (`Pss`): what it holds counting only its share of what it shares.
fn pss_kb(pid: u32) -> u64 {
    let rollup = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap();
    rollup.lines().find_map(|line| line.strip_prefix("Pss:")?.trim().strip_suffix("kB")?.trim().parse().ok()).unwrap()
}

/// What the memory of `pid` is made of, in MB of PSS: the heap, the anonymous mappings (the allocator's
/// other arenas and the big blocks it maps alone), and the mapped files (libraries, fonts, icons).
fn pss_by_kind(pid: u32) -> String {
    let smaps = std::fs::read_to_string(format!("/proc/{pid}/smaps")).unwrap();
    let (mut heap, mut anonymous, mut files) = (0u64, 0u64, 0u64);
    let mut kind = 0;
    for line in smaps.lines() {
        if let Some(pss) = line.strip_prefix("Pss:") {
            let kb: u64 = pss.trim().strip_suffix("kB").unwrap().trim().parse().unwrap();
            match kind {
                0 => heap += kb,
                1 => anonymous += kb,
                _ => files += kb,
            }
        } else if line.split_whitespace().next().is_some_and(|first| first.contains('-') && first.chars().all(|c| c.is_ascii_hexdigit() || c == '-')) {
            let name = line.split_whitespace().nth(5).unwrap_or_default();
            kind = if name == "[heap]" { 0 } else if name.is_empty() || name.starts_with("[anon") { 1 } else { 2 };
        }
    }
    format!("heap {} MB, anonymous {} MB, files {} MB", heap / 1024, anonymous / 1024, files / 1024)
}

/// What the allocator says of itself (`mallinfo2`), if the Loja was started with the shim of the
/// measure (`KOEMA_MEDIDA_ENV=LD_PRELOAD=...` and `MALLOC_DUMP=` in the file `dump`): it dumps on `SIGUSR2`.
fn allocator(pid: u32, dump: &Path) -> Option<String> {
    let _ = std::fs::remove_file(dump);
    let _ = Command::new("kill").args(["-USR2", &pid.to_string()]).status();
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(100));
        if let Ok(text) = std::fs::read_to_string(dump) {
            if text.ends_with('\n') {
                return Some(text.trim().to_owned());
            }
        }
    }
    None
}

/// Opens the page of each of `names` through the search and comes back to the Início after each,
/// and says the memory of the Loja at the start, after each page and at the end.
fn open_pages_and_come_back(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, names: &[&str]) -> Vec<u64> {
    let pid = loja.child.id();
    koema_comp.until(loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    let mut seen_rss = vec![rss_kb(pid)];
    // by hand: `KOEMA_MEDIDA_PONTOS=10,20,30` says the PSS, what it is made of and the allocator's words at those pages
    let points: Vec<usize> = std::env::var("KOEMA_MEDIDA_PONTOS").ok().map(|list| list.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
    let dump = std::env::var("MALLOC_DUMP").ok().map(PathBuf::from);
    let report = |label: &str, koema_comp: &mut KoemaComp, loja: &mut Loja| {
        // the memory is given back two seconds after the last page
        koema_comp.wait(loja, Duration::from_secs(3));
        let allocator = dump.as_deref().and_then(|dump| allocator(pid, dump)).unwrap_or_default();
        eprintln!("MEASURE {label}: rss {} MB, pss {} MB; {}; {allocator}", rss_kb(pid) / 1024, pss_kb(pid) / 1024, pss_by_kind(pid));
    };
    report("start", koema_comp, loja);
    for (done, name) in names.iter().enumerate() {
        // the keys of the harness have no accents: the search does not tell them apart
        let typed: String = name.to_lowercase().chars().map(|c| match c { 'á' | 'ã' | 'â' => 'a', 'é' | 'ê' => 'e', 'í' => 'i', 'ó' | 'ô' | 'õ' => 'o', 'ú' => 'u', 'ç' => 'c', c => c }).collect();
        koema_comp.chord(loja, &[CTRL, F]);
        koema_comp.type_text(loja, &typed);
        koema_comp.until(loja, &world.seen, "the result", |s| s.find("list item", name).is_some());
        // `KOEMA_MEDIDA_FLUXO=resultados`: only the page of results, no app page
        if std::env::var("KOEMA_MEDIDA_FLUXO").is_ok_and(|flow| flow == "resultados") {
            koema_comp.wait(loja, Duration::from_millis(1500));
            seen_rss.push(rss_kb(pid));
            koema_comp.type_key(loja, ESC);
            koema_comp.until(loja, &world.seen, "the Início again", |s| s.find("heading", "Destaques").is_some() && !s.says("Resultados para"));
        } else {
        koema_comp.type_key(loja, DOWN);
        koema_comp.type_key(loja, ENTER);
        koema_comp.until(loja, &world.seen, "the page", |s| s.says("Informações") && s.find("heading", name).is_some());
        // the pictures come from the cache; time to decode and show them
        koema_comp.wait(loja, Duration::from_millis(1500));
        seen_rss.push(rss_kb(pid));
        koema_comp.type_key(loja, ESC);
        koema_comp.until(loja, &world.seen, "the results again", |s| s.says(&format!("Resultados para «{typed}»")));
        koema_comp.type_key(loja, ESC);
        koema_comp.until(loja, &world.seen, "the Início again", |s| s.find("heading", "Destaques").is_some() && !s.says("Resultados para"));
        }
        if points.contains(&(done + 1)) {
            report(&format!("back at the Início after {} pages", done + 1), koema_comp, loja);
        }
    }
    koema_comp.wait(loja, Duration::from_secs(3));
    seen_rss.push(rss_kb(pid));
    seen_rss
}

/// By hand: the memory of the Loja across ten app pages with big pictures.
#[test]
#[ignore = "a measurement by hand"]
fn measure_the_memory_across_ten_pages() {
    // `KOEMA_MEDIDA_PAGINAS=50 KOEMA_MEDIDA_TODAS=1`: that many different pages (every app gets big screenshots)
    let pages: usize = std::env::var("KOEMA_MEDIDA_PAGINAS").ok().and_then(|n| n.parse().ok()).unwrap_or(10);
    let mut setup = Setup { big_screenshots: Some(pages.max(12)), ..Setup::default() };
    // `KOEMA_MEDIDA_ENV=NAME=VALUE;NAME=VALUE` gives the Loja more variables, to tell what holds the memory
    for pair in std::env::var("KOEMA_MEDIDA_ENV").unwrap_or_default().split(';') {
        if let Some((name, value)) = pair.split_once('=') {
            setup.extra_env.push((Box::leak(name.to_owned().into_boxed_str()), value.to_owned()));
        }
    }
    if let Ok(dump) = std::env::var("MALLOC_DUMP") {
        setup.extra_env.push(("MALLOC_DUMP", dump));
    }
    if let Ok(renderer) = std::env::var("KOEMA_MEDIDA_RENDERER") {
        setup.renderer = Some(Box::leak(renderer.into_boxed_str()));
    }
    let (mut koema_comp, mut loja, world) = open("memoria", &setup);
    let names: Vec<&str> = fixture::names_with_screenshots().into_iter().filter(|name| pages > 42 || name.is_ascii()).take(pages).collect();
    // `KOEMA_MEDIDA_SEM_FIGURAS=1`: the apps that have no screenshots at all
    let names: Vec<&str> = match std::env::var_os("KOEMA_MEDIDA_SEM_FIGURAS") {
        Some(_) => fixture::names().into_iter().filter(|name| name.is_ascii() && !fixture::names_with_screenshots().contains(name)).take(pages).collect(),
        None => names,
    };
    assert_eq!(names.len(), pages, "not enough different pages with pictures: KOEMA_MEDIDA_TODAS=1 gives every app some");
    // `KOEMA_MEDIDA_REPETIR=10`: only the first 10 of them, again and again (what grows with each page, or with each new one?)
    let names: Vec<&str> = match std::env::var("KOEMA_MEDIDA_REPETIR").ok().and_then(|n| n.parse::<usize>().ok()) {
        Some(few) => (0..pages).map(|at| names[at % few]).collect(),
        None => names,
    };
    let rss = open_pages_and_come_back(&mut koema_comp, &mut loja, &world, &names);
    eprintln!("MEASURE rss (MB) start, after each page, at the end: {:?}", rss.iter().map(|kb| kb / 1024).collect::<Vec<_>>());
    // after ten pages and back at the Início: no more than 60 MB above the start
    if pages == 10 {
        assert!(rss.last().unwrap() <= &(rss[0] + 60 * 1024), "{rss:?}");
    }
}
