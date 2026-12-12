//! The real Koema Shell against koemaWM: the `koema-shell` built by Cargo is started by the
//! real `ShellSupervisor`, through its `WAYLAND_SOCKET` handoff, and its only display is a
//! headless koemaWM running in the test thread. No monitor, GPU or user session is involved:
//! the shell gets no `WAYLAND_DISPLAY`, `DISPLAY` or the user's session bus (a dead address,
//! or a private bus of the test's own), and a private
//! `XDG_RUNTIME_DIR` and `XDG_CONFIG_HOME` for its Temas, never the user's, and a sound server
//! address of its own (`private_sound`), never the user's sound.
//! The shell's own stderr shows up in the output.

// the Painel's reader of the accessibility tree, by path, with this crate's private_bus inside it
#[allow(dead_code)]
#[path = "../../koema-painel/tests/seen/mod.rs"]
mod seen;
// the volume's private sound server
#[allow(dead_code)]
mod private_sound;

// a fake media player on the test's private bus, on a thread of its own
#[allow(dead_code)]
mod fake_player;
// a fake app with a tray icon and its menu
#[allow(dead_code)]
mod private_tray;

// a fake BlueZ on the test's own system bus, on a thread of its own
#[allow(dead_code)]
mod private_bluez;
#[allow(dead_code)]
mod private_objects;
// and a fake UDisks2
#[allow(dead_code)]
mod private_udisks;
// and a fake NetworkManager
#[allow(dead_code)]
mod private_logind;
#[allow(dead_code)]
mod private_nm;
// and a fake polkitd
mod executable_file;
#[allow(dead_code)]
mod private_polkit;

// the #[ignore]d picture tests, with this file's helpers
mod camera;
mod password_window;
mod pictures;
#[allow(dead_code)]
#[path = "../../koemawm/tests/common/reference.rs"]
mod reference;

use std::{
    os::{fd::AsFd, unix::fs::DirBuilderExt, unix::net::UnixStream},
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use koema_config::shell::Clock;
use koema_shell::pinned;
use koemawm::{
    BTN_LEFT, BTN_RIGHT, ClientState, State,
    animation::{self, monotonic_now},
    blur::BlurParams,
    effects::{Glass, surface_blur, surface_glass},
    focus::KeyboardFocusTarget,
    shell::{RestartPolicy, ShellSupervisor},
    window::WindowElement,
};
use seen::{
    Seen,
    private_bus::{Bus, owner},
};
use smithay::{
    backend::{
        input::{ButtonState, InputTime, KeyState},
        renderer::utils::with_renderer_surface_state,
    },
    desktop::{PopupManager, layer_map_for_output},
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        rustix::process::{Pid, Signal, kill_process},
        wayland_server::{Display, Resource},
    },
    utils::{Logical, Rectangle, Transform},
    wayland::{
        compositor::{RectangleKind, SurfaceAttributes, with_states},
        shell::wlr_layer::{ExclusiveZone, KeyboardInteractivity, Layer},
        xdg_activation::XdgActivationToken,
    },
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
use wayland_protocols::ext::session_lock::v1::client::{ext_session_lock_manager_v1, ext_session_lock_v1};
use wayland_protocols::xdg::{
    activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

/// Generous: a cold GTK start on a loaded machine or in the container can take seconds.
const TIMEOUT: Duration = Duration::from_secs(60);
const POLICY: RestartPolicy = RestartPolicy {
    delay: Duration::from_millis(100),
    max_failures: 3,
    window: Duration::from_secs(60),
};

struct Koemawm {
    display: Display<State>,
    state: State,
    /// The monitors, left to right.
    outputs: Vec<Output>,
    /// The last input event's time.
    millis: u32,
}

#[derive(Debug, PartialEq)]
struct Bar {
    geometry: Rectangle<i32, Logical>,
    blur: Option<BlurParams>,
    glass: Option<Glass>,
}

#[derive(Debug)]
struct Panel {
    /// Which monitor, left to right.
    monitor: usize,
    /// On its monitor.
    geometry: Rectangle<i32, Logical>,
    layer: Layer,
    blur: Option<BlurParams>,
    glass: Option<Glass>,
    /// Whether it has the keyboard.
    keyboard: bool,
    /// Where the shell told koemaWM it opens from, on the screen.
    origin: Option<Rectangle<i32, Logical>>,
}

impl Koemawm {
    fn new() -> Self {
        let display = Display::<State>::new().unwrap();
        let state = State::new(&display.handle());
        Self {
            display,
            state,
            outputs: Vec::new(),
            millis: 0,
        }
    }

    /// A monitor plugged in right of the others; `serial` tells monitors apart.
    fn add_monitor(&mut self, serial: &str, size: (i32, i32)) -> Output {
        let name = format!("headless-{serial}");
        self.add_monitor_as(&name, ["Koema", "Headless", serial], size)
    }

    /// A monitor plugged in right of the others on `connector`, that says it is `make`, `model`
    /// and `serial`.
    fn add_monitor_as(
        &mut self,
        connector: &str,
        [make, model, serial]: [&str; 3],
        size: (i32, i32),
    ) -> Output {
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: make.into(),
            model: model.into(),
            serial_number: serial.into(),
        };
        let mode = Mode {
            size: size.into(),
            refresh: 60_000,
        };
        let output = self
            .state
            .add_output(connector.into(), properties, mode, Transform::Normal);
        self.outputs.push(output.clone());
        output
    }

    fn remove_monitor(&mut self, output: &Output) {
        self.state.remove_output(output);
        self.outputs.retain(|o| o != output);
    }

    /// One turn of koemaWM's loop. Every turn counts as a drawn frame on every monitor, so the
    /// shell gets its frame callbacks and keeps committing.
    fn turn(&mut self, shell: &mut ShellSupervisor) {
        shell.poll(Instant::now(), &mut self.state.display_handle);
        self.state.dispatch_clients(&mut self.display).unwrap();
        // as koemaWM's loop does: refreshes the space and sends the window list's changes
        self.state.after_dispatch();
        for output in &self.outputs {
            self.state.send_frame_callbacks(output, true, Instant::now());
        }
        self.display.flush_clients().unwrap();
    }

    /// Runs koemaWM until `found` gives something, failing after [`TIMEOUT`].
    fn run_until<T>(
        &mut self,
        shell: &mut ShellSupervisor,
        what: &str,
        mut found: impl FnMut(&Self, &ShellSupervisor) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.turn(shell);
            if let Some(value) = found(self, shell) {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}; shell {:?}, layers {:?}, bars {:?}, Ilha {:?}",
                shell.status(),
                self.layers(),
                self.bars(shell),
                self.island_layout()
            );
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }

    /// The Barra de Tarefas of the shell running now, on its own connection, on `output`.
    fn bar(&self, shell: &ShellSupervisor, output: &Output) -> Option<Bar> {
        let client = shell.client()?.id();
        let map = layer_map_for_output(output);
        let layer = map.layers().find(|layer| {
            layer.namespace() == "koema-taskbar"
                && layer.wl_surface().client().map(|c| c.id()) == Some(client.clone())
        })?;
        Some(Bar {
            geometry: map.layer_geometry(layer)?,
            blur: surface_blur(layer.wl_surface()),
            glass: surface_glass(layer.wl_surface()),
        })
    }

    /// Each monitor's bar, left to right.
    fn bars(&self, shell: &ShellSupervisor) -> Vec<Option<Bar>> {
        self.outputs.iter().map(|o| self.bar(shell, o)).collect()
    }

    /// The bars, once every monitor has one with the Desfoque at `strength`.
    fn bars_with_blur(&self, shell: &ShellSupervisor, strength: u32) -> Option<Vec<Bar>> {
        self.bars(shell)
            .into_iter()
            .map(|bar| bar.filter(|bar| bar.blur.is_some_and(|b| b.strength == strength)))
            .collect()
    }

    /// Where the papel de parede of the shell running now is on each monitor, once every
    /// monitor has one on the Background layer.
    fn wallpapers(&self, shell: &ShellSupervisor) -> Option<Vec<Rectangle<i32, Logical>>> {
        let client = shell.client()?.id();
        self.outputs
            .iter()
            .map(|output| {
                let map = layer_map_for_output(output);
                let layer = map.layers().find(|layer| {
                    layer.namespace() == "koema-wallpaper"
                        && layer.wl_surface().client().map(|c| c.id()) == Some(client.clone())
                })?;
                (layer.layer() == Layer::Background)
                    .then(|| map.layer_geometry(layer))
                    .flatten()
            })
            .collect()
    }

    /// Once each monitor, of these `sizes` in order, has a wallpaper over the whole of it: the
    /// first ones the shell commits may not be.
    fn wallpapers_over(&self, shell: &ShellSupervisor, sizes: &[(i32, i32)]) -> Option<()> {
        let whole: Vec<_> = sizes
            .iter()
            .map(|&size| Rectangle::from_size(size.into()))
            .collect();
        (self.wallpapers(shell)? == whole).then_some(())
    }

    /// Each monitor's wallpaper's exclusive zone, as the shell asked for it: `DontCare` lays it
    /// over the whole monitor, the bar's strip too, whenever the bar came.
    fn wallpaper_zones(&self) -> Vec<ExclusiveZone> {
        let zones = self.outputs.iter().flat_map(|output| {
            let map = layer_map_for_output(output);
            map.layers()
                .filter(|layer| layer.namespace() == "koema-wallpaper")
                .map(|layer| layer.cached_state().exclusive_zone)
                .collect::<Vec<_>>()
        });
        zones.collect()
    }

    /// The layer surfaces the shell running now has, on a monitor or not: a bar the shell
    /// kept after koemaWM closed it shows here.
    fn shell_layer_surfaces(&self, shell: &ShellSupervisor) -> usize {
        let Some(client) = shell.client() else {
            return 0;
        };
        self.state
            .layer_shell_state
            .layer_surfaces()
            .filter(|layer| layer.wl_surface().client().as_ref() == Some(client))
            .count()
    }

    /// The Painéis the shell running now shows, on every monitor.
    fn panels(&self, shell: &ShellSupervisor) -> Vec<Panel> {
        let Some(client) = shell.client() else {
            return Vec::new();
        };
        let keyboard = self.state.seat.get_keyboard().unwrap().current_focus();
        let mut panels = Vec::new();
        for (monitor, output) in self.outputs.iter().enumerate() {
            let map = layer_map_for_output(output);
            for layer in map.layers() {
                if layer.namespace() != "koema-panel" || layer.wl_surface().client().as_ref() != Some(client)
                {
                    continue;
                }
                panels.push(Panel {
                    monitor,
                    geometry: map.layer_geometry(layer).unwrap(),
                    layer: layer.layer(),
                    blur: surface_blur(layer.wl_surface()),
                    glass: surface_glass(layer.wl_surface()),
                    keyboard: keyboard == Some(KeyboardFocusTarget::Surface(layer.wl_surface().clone())),
                    origin: self.state.panel_origin(layer.wl_surface()),
                });
            }
        }
        panels
    }

    /// Where the one Painel opens from as koemaWM had it at the first turn the Painel had a
    /// buffer, so on screen: `Some(None)` if it had none by then.
    fn origin_when_shown(&self, shell: &ShellSupervisor) -> Option<Option<Rectangle<i32, Logical>>> {
        let client = shell.client()?;
        let mut panels = self.outputs.iter().flat_map(|output| {
            let map = layer_map_for_output(output);
            map.layers()
                .filter(|layer| layer.namespace() == "koema-panel")
                .map(|layer| layer.wl_surface().clone())
                .collect::<Vec<_>>()
        });
        let panel = panels.find(|surface| surface.client().as_ref() == Some(client))?;
        let shown = with_renderer_surface_state(&panel, |state| state.buffer().is_some());
        shown?.then(|| self.state.panel_origin(&panel))
    }

    /// The one Painel, once it has the keyboard.
    fn panel_with_the_keyboard(&self, shell: &ShellSupervisor) -> Option<Panel> {
        let mut panels = self.panels(shell);
        (panels.len() == 1 && panels[0].keyboard).then(|| panels.remove(0))
    }

    /// No Painel left, and the keyboard with `window`, or with nothing.
    fn no_panel(&self, shell: &ShellSupervisor, window: Option<&WindowElement>) -> Option<()> {
        let keyboard = self.state.seat.get_keyboard().unwrap().current_focus();
        let with = window.cloned().map(KeyboardFocusTarget::Window);
        (self.panels(shell).is_empty() && keyboard == with).then_some(())
    }

    /// The next input event's time: a second apart, so no two clicks make a double click.
    fn time(&mut self) -> InputTime {
        self.millis += 1000;
        InputTime::from_millis(self.millis)
    }

    fn type_key(&mut self, evdev_code: u32) {
        let keycode = Keycode::new(evdev_code + 8); // xkb keycodes are evdev codes + 8
        let time = self.time();
        self.state.key(keycode, KeyState::Pressed, time);
        self.state.key(keycode, KeyState::Released, time);
    }

    /// Types `text`, lower-case letters of a US keyboard only.
    fn type_text(&mut self, text: &str) {
        // the evdev codes of each row of letters run from its first letter's
        for letter in text.chars() {
            let (row, first) = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
                .into_iter()
                .find(|(row, _)| row.contains(letter))
                .expect("a lower-case letter");
            self.type_key(first + row.find(letter).unwrap() as u32);
        }
    }

    /// Holds `evdev_codes` down in order, then lets them go.
    fn chord(&mut self, evdev_codes: &[u32]) {
        let time = self.time();
        for code in evdev_codes {
            self.state.key(Keycode::new(code + 8), KeyState::Pressed, time);
        }
        for code in evdev_codes.iter().rev() {
            self.state.key(Keycode::new(code + 8), KeyState::Released, time);
        }
    }

    /// Each monitor's layer surfaces, by namespace in alphabetical order.
    fn layers(&self) -> Vec<Vec<String>> {
        let namespaces = |output| {
            let map = layer_map_for_output(output);
            let mut namespaces: Vec<_> = map.layers().map(|l| l.namespace().to_owned()).collect();
            namespaces.sort();
            namespaces
        };
        self.outputs.iter().map(namespaces).collect()
    }
}

fn is_koema_shell(koemawm: &Koemawm, shell: &ShellSupervisor) -> bool {
    let client = shell.client().unwrap();
    client.get_credentials(&koemawm.state.display_handle).is_ok()
        && client.get_data::<ClientState>().unwrap().is_koema_shell
}

/// The real shell, started through `env` so that it gets only the environment set here; `env`
/// execs it, so the supervised pid is the shell's. `renderer` is `GSK_RENDERER`, or `None` for
/// GTK's default. What it shows is read only by a test that passes `seen`.
fn real_shell(
    runtime_dir: &std::path::Path,
    renderer: Option<&str>,
    bus: Option<&Bus>,
    seen: Option<&Seen>,
) -> ShellSupervisor {
    started_as_the_shell(
        runtime_dir,
        renderer,
        bus,
        seen,
        &[env!("CARGO_BIN_EXE_koema-shell")],
    )
}

/// `command`, `env`'s, started as [`real_shell`] starts the shell, in the same environment.
fn started_as_the_shell(
    runtime_dir: &std::path::Path,
    renderer: Option<&str>,
    bus: Option<&Bus>,
    seen: Option<&Seen>,
    command: &[&str],
) -> ShellSupervisor {
    let mut args: Vec<String> = ["WAYLAND_DISPLAY", "DISPLAY", "GDK_BACKEND", "GSK_RENDERER"]
        .iter()
        .flat_map(|var| ["-u".to_owned(), var.to_string()])
        .collect();
    // no test sees the backlight of the machine it runs on: a folder of its own, there only
    // when the test makes it
    args.push(format!(
        "KOEMA_BACKLIGHT_DIR={}",
        runtime_dir.join("backlight").display()
    ));
    // nor runs the real `ddcutil`, which would write to the monitor of whoever runs the tests:
    // a program of the test's own, there only when the test puts it
    args.push(format!(
        "KOEMA_DDCUTIL={}",
        runtime_dir.join("ddcutil/ddcutil").display()
    ));
    // nor does the watch on print jobs ask the CUPS of the machine: a socket that is not there
    args.push(format!(
        "KOEMA_CUPS_SOCKET={}",
        runtime_dir.join("no-cups.sock").display()
    ));
    args.push(format!("XDG_RUNTIME_DIR={}", runtime_dir.display()));
    // a private bus, or an address that leads nowhere: never the user's session bus
    args.push(match bus {
        Some(bus) => format!("DBUS_SESSION_BUS_ADDRESS={}", bus.address),
        None => format!(
            "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
            runtime_dir.join("no-bus").display()
        ),
    });
    // the system bus of this runtime folder, started by the test (`Bus::system`) or nowhere:
    // never the machine's BlueZ, NetworkManager or logind
    args.push(format!(
        "DBUS_SYSTEM_BUS_ADDRESS={}",
        seen::private_bus::system_address(runtime_dir)
    ));
    // nor the machine's Bluetooth radio: a file of this runtime folder stands for /dev/rfkill
    args.push(format!("KOEMA_RFKILL={}", runtime_dir.join("rfkill").display()));
    // nor polkit's helper, which runs PAM on the real accounts of this machine: a script of this
    // runtime folder (the Shell's `scripted_helper`), whose first line is the password it takes
    args.push(format!(
        "KOEMA_POLKIT_HELPER={}",
        runtime_dir.join("polkit-helper").display()
    ));
    // the session polkitd is told of, whatever the developer's own is
    args.push("XDG_SESSION_ID=c7".to_owned());
    // the private sound server of this runtime folder, started by the test or nowhere: never
    // the user's sound
    let runtime = runtime_dir.file_name().unwrap().to_str().unwrap();
    args.push(format!("PULSE_SERVER={}", private_sound::address(runtime)));
    // never the user's ~/.config/koema/
    args.push(format!(
        "XDG_CONFIG_HOME={}",
        runtime_dir.join("config").display()
    ));
    // nor the user's own app files: the system's only, and those a test adds
    args.push(format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()));
    // nor the user's home, caches or state
    let home = runtime_dir.join("home");
    args.push(format!("HOME={}", home.display()));
    // one cache for every test, kept warm: a cold shader cache slows each start
    let cache = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    args.push(format!("XDG_CACHE_HOME={}", cache.display()));
    args.push(format!("XDG_STATE_HOME={}", home.join(".local/state").display()));
    // the texts as the source writes them, whatever the language of the machine
    args.push("LC_ALL=C.UTF-8".to_owned());
    match seen {
        Some(seen) => {
            args.push("GTK_A11Y=atspi".to_owned());
            args.push(format!("AT_SPI_BUS_ADDRESS={}", seen.address()));
        }
        None => args.push("GTK_A11Y=none".to_owned()),
    }
    // claro ou escuro is announced in Koema's session (below): never to the developer's dconf
    args.push("GSETTINGS_BACKEND=memory".to_owned());
    // as koemaWM sets it for what it starts: the apps a menu shows depend on it
    args.push("XDG_CURRENT_DESKTOP=Koema".to_owned());
    if let Some(renderer) = renderer {
        args.push(format!("GSK_RENDERER={renderer}"));
    }
    args.extend(command.iter().map(|arg| arg.to_string()));
    ShellSupervisor::new("env".into(), args.into_iter().map(Into::into).collect(), POLICY)
}

/// Pins `apps` for the shell of `runtime_dir`: with no pinned file, it would pin what is
/// installed on this machine, where the tests click.
/// A place the tests click, in whole pixels.
fn to_point((x, y): (f64, f64)) -> (i32, i32) {
    (x as i32, y as i32)
}

fn pin(runtime_dir: &std::path::Path, apps: &[&str]) {
    let apps: Vec<_> = apps.iter().map(|app| app.to_string()).collect();
    pinned::write(&runtime_dir.join("config/koema"), &apps).unwrap();
    // no alternador de Áreas de Trabalho unless a test asks for it: the places on the bar that
    // the tests from before it click count
    let shell = runtime_dir.join("config/koema/shell.toml");
    if !shell.exists() {
        std::fs::write(shell, "workspace_switcher = false\n").unwrap();
    }
}

/// Puts the alternador de Áreas de Trabalho on the bars of the shell of `runtime_dir`, as with
/// no `shell.toml`.
fn with_the_alternador(runtime_dir: &std::path::Path) {
    std::fs::write(runtime_dir.join("config/koema/shell.toml"), "").unwrap();
}

fn runtime_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    // no Ilha unless a test puts one in: the areas and surfaces the tests from before it count
    island(&dir, "bar = []\n");
    dir
}

/// Saves `toml` as the `island.toml` of the shell of `runtime_dir`.
fn island(runtime_dir: &std::path::Path, toml: &str) {
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("island.toml"), toml).unwrap();
}

/// The bar of a monitor of `size`: anchored to the bottom edge, full width, 48 high, with the
/// Desfoque over all of it.
fn bottom_bar(size: (i32, i32), strength: u32) -> Bar {
    Bar {
        geometry: Rectangle::new((0, size.1 - 48).into(), (size.0, 48).into()),
        blur: Some(BlurParams {
            region: Rectangle::new((0, 0).into(), (size.0, 48).into()),
            corner_radius: 0,
            strength,
        }),
        glass: None,
    }
}

/// The built-in Temas' Vidro Líquido as koemaWM has it: the defaults with the refraction raised
/// to 1, and the `shadow` given (0 on the bar, which does not float).
fn builtin_glass(shadow: u32) -> Glass {
    Glass {
        refraction: koemawm::blur::Refraction {
            width: 12,
            intensity: 1000,
        },
        rim: 600,
        rim_width: 3,
        rim_color: 0xffffffff,
        shadow,
        shadow_size: 16,
        shadow_color: 0x000000ff,
    }
}

/// Koema Escuro's bar on a monitor of `size`: its glass over a Desfoque of 3 steps.
fn builtin_bar(size: (i32, i32)) -> Bar {
    Bar {
        glass: Some(builtin_glass(0)),
        ..bottom_bar(size, 3)
    }
}

/// "o Shell reiniciado volta a ter o Desfoque", a bar on each monitor that comes and goes with
/// it, a Tema saved changing the bars, and the Desfoque the Tema declares, with the real shell.
fn a_bar_on_each_monitor_with_its_blur_across_tema_changes_hotplug_and_a_restart(renderer: Option<&str>) {
    let runtime_dir = runtime_dir(renderer.unwrap_or("default"));
    // no shell.toml yet, as on a new machine: Koema Escuro
    let config = runtime_dir.join("config/koema");
    let themes = config.join("themes");
    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    let middle = (1920, 1080);
    let right = (1024, 768);
    koemawm.add_monitor("1", left);
    let second = koemawm.add_monitor("2", middle);
    let mut shell = real_shell(&runtime_dir, renderer, None, None);

    let bars = koemawm.run_until(&mut shell, "a bar with a Desfoque on each monitor", |k, s| {
        k.bars_with_blur(s, 3)
    });
    assert!(is_koema_shell(&koemawm, &shell));
    // The papel de parede, behind everything on each monitor
    koemawm.run_until(
        &mut shell,
        "a wallpaper over the whole of each monitor, the bar's strip too, for the Desfoque to \
         blur it",
        |k, s| k.wallpapers_over(s, &[left, middle]),
    );
    assert_eq!(koemawm.wallpaper_zones(), [ExclusiveZone::DontCare; 2]);
    // GTK declares the wallpaper opaque, all of it, so an opaque window
    // moving over it uncovers nothing and the Desfoque is not captured again
    for (output, size) in koemawm.outputs.iter().zip([left, middle]) {
        let map = layer_map_for_output(output);
        let wallpaper = map.layers().find(|l| l.namespace() == "koema-wallpaper");
        let opaque = with_states(wallpaper.unwrap().wl_surface(), |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let region = attributes.current().opaque_region.clone();
            let rects = region.map(|r| r.rects).unwrap_or_default();
            rects
                .iter()
                .map(|(kind, rect)| (matches!(kind, RectangleKind::Add), *rect))
                .collect::<Vec<_>>()
        });
        let whole = Rectangle::from_size(size.into());
        assert_eq!(opaque, [(true, whole)], "opaque, all of it");
    }
    assert_eq!(
        koemawm.state.space.elements().count(),
        0,
        "the wallpaper is no window, for the window list"
    );
    assert_eq!(
        koemawm.state.seat.get_keyboard().unwrap().current_focus(),
        None,
        "nor does it take the keyboard"
    );
    assert_eq!(
        bars,
        [builtin_bar(left), builtin_bar(middle)],
        "each bar anchored to the bottom edge of its monitor, full width, with Koema Escuro's \
         Desfoque over all of it"
    );
    assert_eq!(
        koemawm.state.usable_area(&second),
        Rectangle::new((1280, 0).into(), (1920, 1032).into()),
        "each bar's exclusive zone is reserved on its own monitor, and the wallpaper's none"
    );
    assert_eq!(
        koemawm.shell_layer_surfaces(&shell),
        4,
        "a bar and a wallpaper per monitor"
    );

    let first = shell.pid().unwrap();

    // The Tema chosen in the configuration draws the bars, and saving
    // either file changes them without a restart
    // (GIO looks for a directory that does not exist yet every few seconds)
    std::fs::create_dir_all(&themes).unwrap();
    let blurred = |strength: &str, more: &str| {
        let css = format!(
            ".taskbar {{ min-height: 48px; background: black; -koema-blur-strength: {strength};{more} }}\n"
        );
        std::fs::write(themes.join("blurred.css"), css).unwrap();
    };
    blurred("0.75", " -koema-blur-corner-radius: 12px;");
    std::fs::write(config.join("shell.toml"), "theme = \"blurred.css\"\n").unwrap();
    let bars = koemawm.run_until(&mut shell, "strength 6 from the Tema chosen", |k, s| {
        k.bars_with_blur(s, 6)
    });
    let rounded = |size: (i32, i32), strength| {
        let mut bar = bottom_bar(size, strength);
        bar.blur.as_mut().unwrap().corner_radius = 12;
        bar
    };
    assert_eq!(
        bars,
        [rounded(left, 6), rounded(middle, 6)],
        "the strength and the corners the Tema declares for .taskbar"
    );
    // GTK gets the same text, and draws the same: only the Desfoque changes
    blurred("0.50", " -koema-blur-corner-radius: 12px;");
    let bars = koemawm.run_until(&mut shell, "strength 4 from the Tema saved", |k, s| {
        k.bars_with_blur(s, 4)
    });
    assert_eq!(bars, [rounded(left, 4), rounded(middle, 4)]);
    // The general strength multiplies the Tema's, and 0 turns it off
    std::fs::write(
        config.join("shell.toml"),
        "theme = \"blurred.css\"\nblur_strength = 0.5\n",
    )
    .unwrap();
    koemawm.run_until(&mut shell, "strength 2, half the Tema's", |k, s| {
        k.bars_with_blur(s, 2)
    });
    std::fs::write(
        config.join("shell.toml"),
        "theme = \"blurred.css\"\nblur_strength = 0\n",
    )
    .unwrap();
    koemawm.run_until(&mut shell, "the bars without Desfoque", |k, s| {
        k.bars(s)
            .iter()
            .all(|bar| bar.as_ref().is_some_and(|bar| bar.blur.is_none()))
            .then_some(())
    });
    assert_eq!(shell.pid(), Some(first), "nothing was restarted");

    std::fs::write(
        themes.join("thin.css"),
        ".taskbar { min-height: 40px; background: black; }\n",
    )
    .unwrap();
    std::fs::write(config.join("shell.toml"), "theme = \"thin.css\"\n").unwrap();
    koemawm.run_until(
        &mut shell,
        "the bars 40 high and without Desfoque, from the Tema chosen",
        |k, s| {
            k.bars(s)
                .iter()
                .all(|bar| {
                    bar.as_ref()
                        .is_some_and(|bar| bar.geometry.size.h == 40 && bar.blur.is_none())
                })
                .then_some(())
        },
    );
    assert_eq!(
        koemawm.state.usable_area(&second),
        Rectangle::new((1280, 0).into(), (1920, 1040).into()),
        "the exclusive zone follows the Tema"
    );
    // saved as editors often do: a new file renamed over the old one
    std::fs::write(
        themes.join("thin.css.new"),
        ".taskbar { min-height: 56px; background: black; -koema-blur-strength: 0.5; }\n",
    )
    .unwrap();
    std::fs::rename(themes.join("thin.css.new"), themes.join("thin.css")).unwrap();
    let bars = koemawm.run_until(
        &mut shell,
        "the bars 56 high with a Desfoque, from the Tema saved",
        |k, s| {
            k.bars_with_blur(s, 4)
                .filter(|bars| bars.iter().all(|bar| bar.geometry.size.h == 56))
        },
    );
    assert_eq!(
        bars.iter()
            .map(|bar| bar.blur.unwrap().region.size.into())
            .collect::<Vec<(i32, i32)>>(),
        [(1280, 56), (1920, 56)],
        "the region follows the bar's new height"
    );
    std::fs::write(config.join("shell.toml"), "theme = \"Koema Escuro\"\n").unwrap();
    koemawm.run_until(&mut shell, "the bars back to Koema Escuro's 48", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|bars| *bars == [builtin_bar(left), builtin_bar(middle)])
    });
    assert_eq!(shell.pid(), Some(first), "nothing was restarted");

    // a Tema other than the one at startup, for the bar to come
    blurred("0.5", "");
    std::fs::write(config.join("shell.toml"), "theme = \"blurred.css\"\n").unwrap();
    koemawm.run_until(&mut shell, "strength 4 from the Tema chosen", |k, s| {
        k.bars_with_blur(s, 4)
    });
    koemawm.add_monitor("3", right);
    let bars = koemawm.run_until(&mut shell, "a bar on the monitor plugged in", |k, s| {
        k.bars_with_blur(s, 4)
    });
    assert_eq!(
        bars,
        [bottom_bar(left, 4), bottom_bar(middle, 4), bottom_bar(right, 4)],
        "the new monitor's bar asks for its own Desfoque, from the Tema in force"
    );
    koemawm.run_until(&mut shell, "a wallpaper on the monitor plugged in", |k, s| {
        k.wallpapers_over(s, &[left, middle, right])
    });

    koemawm.remove_monitor(&second);
    koemawm.run_until(
        &mut shell,
        "the shell lets go of the unplugged monitor's bar and wallpaper",
        |k, s| (k.shell_layer_surfaces(s) == 4).then_some(()),
    );
    assert_eq!(
        koemawm.bars(&shell),
        [Some(bottom_bar(left, 4)), Some(bottom_bar(right, 4))],
        "the other bars stay"
    );
    assert_eq!(
        koemawm.layers(),
        [BAR_AND_WALLPAPER, BAR_AND_WALLPAPER],
        "the unplugged monitor's bar and wallpaper did not move to another monitor"
    );

    // the closed bar is gone from what a new Tema changes; the others still follow it
    blurred("0.75", "");
    koemawm.run_until(&mut shell, "strength 6 on the bars left", |k, s| {
        k.bars_with_blur(s, 6)
    });
    assert_eq!(shell.pid(), Some(first), "nothing was restarted");
    assert_eq!(koemawm.shell_layer_surfaces(&shell), 4, "still no orphan bar");
    assert_eq!(koemawm.layers(), [BAR_AND_WALLPAPER, BAR_AND_WALLPAPER]);

    // by its pid, never by name: an unrelated `koema-shell` may be running on this machine
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();
    let bars = koemawm.run_until(&mut shell, "a restarted shell's bars with a Desfoque", |k, s| {
        s.pid()
            .filter(|&pid| pid != first)
            .and_then(|_| k.bars_with_blur(s, 6))
    });
    assert!(
        is_koema_shell(&koemawm, &shell),
        "the new connection is the Koema Shell's"
    );
    assert_eq!(
        bars,
        [bottom_bar(left, 6), bottom_bar(right, 6)],
        "every restarted bar asks for the Desfoque again, as the Tema declares it"
    );
    koemawm.run_until(&mut shell, "the restarted shell's wallpapers", |k, s| {
        k.wallpapers_over(s, &[left, right])
    });
    assert_eq!(
        koemawm.layers(),
        [BAR_AND_WALLPAPER, BAR_AND_WALLPAPER],
        "the old bars and wallpapers are gone"
    );
    assert_eq!(koemawm.shell_layer_surfaces(&shell), 4);

    // with no monitor left the shell keeps running, and the next monitor gets a bar
    let restarted = shell.pid().unwrap();
    for output in koemawm.outputs.clone() {
        koemawm.remove_monitor(&output);
    }
    koemawm.run_until(&mut shell, "the shell lets go of every bar", |k, s| {
        (k.shell_layer_surfaces(s) == 0).then_some(())
    });
    for _ in 0..50 {
        koemawm.turn(&mut shell);
        thread::sleep(Duration::from_millis(5));
    }
    koemawm.add_monitor("4", left);
    let bars = koemawm.run_until(&mut shell, "a bar on the monitor that came", |k, s| {
        k.bars_with_blur(s, 6)
    });
    assert_eq!(bars, [bottom_bar(left, 6)]);
    koemawm.run_until(&mut shell, "a wallpaper on the monitor that came", |k, s| {
        k.wallpapers_over(s, &[left])
    });
    assert_eq!(shell.pid(), Some(restarted), "the shell was not restarted");
}

/// Each monitor's layer surfaces from the shell, by namespace: [`Koemawm::layers`].
const BAR_AND_WALLPAPER: [&str; 2] = ["koema-taskbar", "koema-wallpaper"];

#[test]
fn with_gtks_default_renderer() {
    a_bar_on_each_monitor_with_its_blur_across_tema_changes_hotplug_and_a_restart(None);
}

#[test]
fn with_the_cairo_renderer() {
    a_bar_on_each_monitor_with_its_blur_across_tema_changes_hotplug_and_a_restart(Some("cairo"));
}

/// The Vidro Líquido a Tema declares reaches koemaWM, which offers it, with
/// the Tema's values; `blur_strength = 0` leaves the glass without blur, and a Tema with a
/// Desfoque alone or with no effect replaces it.
#[test]
fn the_shell_asks_for_the_glass_the_tema_declares() {
    let runtime_dir = runtime_dir("glass");
    let config = runtime_dir.join("config/koema");
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    let tema = |koema: &str| {
        let css = format!(".taskbar {{ min-height: 48px; background: black; {koema} }}\n");
        std::fs::write(themes.join("glass.css"), css).unwrap();
    };
    let glass = "-koema-blur-corner-radius: 16px; -koema-glass: on; -koema-glass-refraction: 0.75; \
                 -koema-glass-rim-color: rgba(255, 0, 0, 0.5); -koema-glass-shadow-size: 24px;";
    tema(glass);
    std::fs::write(config.join("shell.toml"), "theme = \"glass.css\"\n").unwrap();
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);

    let expected = |strength| {
        let mut bar = bottom_bar(size, strength);
        bar.blur.as_mut().unwrap().corner_radius = 16;
        bar.glass = Some(Glass {
            refraction: koemawm::blur::Refraction {
                width: 12,
                intensity: 750,
            },
            rim: 600,
            rim_width: 3,
            rim_color: 0xff000080,
            shadow: 350,
            shadow_size: 24,
            shadow_color: 0x000000ff,
        });
        bar
    };
    let bar = koemawm.run_until(&mut shell, "the bar's glass", |k, s| {
        k.bar(s, &output).filter(|bar| bar.glass.is_some())
    });
    assert_eq!(
        bar,
        expected(3),
        "the Tema's values, the defaults for the rest, over the whole bar"
    );

    std::fs::write(
        config.join("shell.toml"),
        "theme = \"glass.css\"\nblur_strength = 0\n",
    )
    .unwrap();
    koemawm.run_until(&mut shell, "the glass without blur", |k, s| {
        k.bar(s, &output).filter(|bar| *bar == expected(0))
    });

    std::fs::write(config.join("shell.toml"), "theme = \"glass.css\"\n").unwrap();
    tema("-koema-blur-strength: 0.5;");
    koemawm.run_until(&mut shell, "a Desfoque alone in place of the glass", |k, s| {
        k.bar(s, &output).filter(|bar| *bar == bottom_bar(size, 4))
    });

    tema(glass);
    koemawm.run_until(&mut shell, "the glass again", |k, s| {
        k.bar(s, &output).filter(|bar| *bar == expected(3))
    });
    tema("");
    koemawm.run_until(&mut shell, "no effect left", |k, s| {
        k.bar(s, &output)
            .filter(|bar| bar.blur.is_none() && bar.glass.is_none())
    });
}

/// The shell's tray reaches its session bus (here a private one, the only
/// bus it knows): with no watcher there, the shell becomes it.
#[test]
fn on_its_session_bus_the_shell_runs_the_tray() {
    let runtime_dir = runtime_dir("bus");
    let bus = Bus::start("with-koemawm");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), None);
    koemawm.run_until(&mut shell, "the shell is the tray's watcher", |_, _| {
        owner(&probe, "org.kde.StatusNotifierWatcher")
    });
}

/// With another program answering for the notifications on its bus, the
/// shell waits for the name and says so in the faixa de erros; when that program goes, the shell
/// takes the name and the line goes away.
#[test]
fn the_shell_waits_for_the_notifications_name_says_so_and_takes_it_when_the_other_goes() {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let runtime_dir = runtime_dir("notifications-owner");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-notifications");
    let probe = bus.connect();
    let other = bus.connect();
    let asked = other.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(NAME, 0u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    );
    assert_eq!(
        asked.unwrap().get::<(u32,)>(),
        Some((1,)),
        "the other program owns the name"
    );
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), None);
    koemawm.run_until(&mut shell, "the strip says another program answers", |k, s| {
        k.error_strips(s)
    });
    assert_eq!(
        owner(&probe, NAME),
        other.unique_name().map(Into::into),
        "not taken by force"
    );

    other.close_sync(None::<&gio::Cancellable>).unwrap();
    koemawm.run_until(&mut shell, "the shell answers for the notifications", |k, _| {
        (owner(&probe, NAME).is_some() && k.no_error_strip()).then_some(())
    });
}

/// A shell born while the session bus is down stays up (no restart loop) and, when
/// the bus comes back at the same address, ends so koemaWM starts it again: the new one owns the
/// notifications and the tray.
#[test]
fn a_shell_born_without_the_session_bus_is_restarted_when_the_bus_comes_back() {
    let runtime_dir = runtime_dir("bus-born-down");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    // no bus at the address the shell is given
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the shell is up", |k, s| {
        k.bars(s).iter().all(Option::is_some).then_some(())
    });
    let first = shell.pid().unwrap();
    // longer than the shell's 2 s check, which does not end it while the bus is down
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        koemawm.turn(&mut shell);
        thread::sleep(Duration::from_millis(5));
        assert_eq!(shell.pid(), Some(first), "no restart without the bus");
    }

    let bus = Bus::session(&runtime_dir);
    let probe = bus.connect();
    koemawm.run_until(&mut shell, "the restarted shell owns both names", |_, s| {
        (s.pid() != Some(first)
            && owner(&probe, "org.freedesktop.Notifications").is_some()
            && owner(&probe, "org.kde.StatusNotifierWatcher").is_some())
        .then_some(())
    });
}

/// An Aviso's surface.
#[derive(Debug)]
struct Aviso {
    /// Which monitor, left to right.
    monitor: usize,
    /// On its monitor.
    geometry: Rectangle<i32, Logical>,
    layer: Layer,
    keyboard: KeyboardInteractivity,
    /// Whether it asked for its Desfoque or its Vidro.
    glass: bool,
}

impl Koemawm {
    /// The Avisos laid out, monitor by monitor, each monitor's from the bottom one up.
    fn avisos(&self) -> Vec<Aviso> {
        let mut avisos = Vec::new();
        for (monitor, output) in self.outputs.iter().enumerate() {
            let map = layer_map_for_output(output);
            let mut here: Vec<_> = map
                .layers()
                .filter(|layer| layer.namespace() == "koema-notification")
                .filter_map(|layer| {
                    Some(Aviso {
                        monitor,
                        geometry: map.layer_geometry(layer).filter(|g| !g.size.is_empty())?,
                        layer: layer.layer(),
                        keyboard: layer.cached_state().keyboard_interactivity,
                        glass: surface_blur(layer.wl_surface()).is_some()
                            || surface_glass(layer.wl_surface()).is_some(),
                    })
                })
                .collect();
            here.sort_by_key(|aviso| -aviso.geometry.loc.y);
            avisos.extend(here);
        }
        avisos
    }

    /// Once there are `count` Avisos, each with its glass.
    fn avisos_when(&self, count: usize) -> Option<Vec<Aviso>> {
        let avisos = self.avisos();
        (avisos.len() == count && avisos.iter().all(|aviso| aviso.glass)).then_some(avisos)
    }
}

/// An app on `bus` sends a notification, from a thread of its own: koemaWM's loop goes on while
/// the shell answers.
fn notify(bus: &Bus, summary: &'static str, timeout: i32, urgency: u8) -> thread::JoinHandle<u32> {
    notify_as(bus, 0, String::new(), summary, timeout, urgency)
}

/// As [`notify`], in place of the notification `replaces` (0 for none) and with `icon`.
fn notify_as(
    bus: &Bus,
    replaces: u32,
    icon: String,
    summary: &'static str,
    timeout: i32,
    urgency: u8,
) -> thread::JoinHandle<u32> {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let app = bus.connect();
    thread::spawn(move || {
        let hints = std::collections::HashMap::from([("urgency", urgency.to_variant())]);
        let no_actions: Vec<String> = Vec::new();
        let args = (
            "Teste", replaces, icon, summary, "o corpo", no_actions, hints, timeout,
        );
        let answer = app.call_sync(
            Some(NAME),
            "/org/freedesktop/Notifications",
            NAME,
            "Notify",
            Some(&args.to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
        );
        answer.unwrap().get::<(u32,)>().unwrap().0
    })
}

/// Each Notificação shows as an Aviso in the bottom right corner of the
/// monitor the user is on, above the bar and the faixa de erros, three at most, stacked upwards;
/// it leaves the keyboard and the room of the windows alone, goes by itself after its time, and
/// its button dismisses it.
#[test]
fn avisos_show_on_the_users_monitor_above_the_bar_leave_the_keyboard_alone_and_go() {
    const NAME: &str = "org.freedesktop.Notifications";
    const GAP: i32 = 8;
    let runtime_dir = runtime_dir("avisos");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    let bus = Bus::start("with-koemawm-avisos");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    let (left, right) = ((1280, 720), (1024, 768));
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", right);
    koemawm.state.load_config(&config);
    let seen = Seen::start("avisos");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bars, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3).filter(|_| owner(&probe, NAME).is_some())
    });
    let usable: Vec<_> = koemawm
        .outputs
        .iter()
        .map(|o| koemawm.state.usable_area(o))
        .collect();

    // one that goes by itself
    let time = koemawm.time();
    koemawm
        .state
        .pointer_motion((f64::from(left.0) + 100.0, 100.0).into(), time);
    koemawm.idle(&mut shell);
    notify(&bus, "passa", 1000, 1);
    let avisos = koemawm.run_until(&mut shell, "an Aviso", |k, _| k.avisos_when(1));
    // the pointer over it holds its time
    let Rectangle { loc, size } = avisos[0].geometry;
    let over = (
        f64::from(left.0 + loc.x + size.w / 2),
        f64::from(loc.y + size.h / 2),
    );
    let time = koemawm.time();
    koemawm.state.pointer_motion(over.into(), time);
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.avisos().len(), 1, "held, past its time");
    let time = koemawm.time();
    koemawm
        .state
        .pointer_motion((f64::from(left.0) + 100.0, 100.0).into(), time);
    koemawm.run_until(&mut shell, "it goes after its time", |k, _| k.avisos_when(0));

    // on the pointer's monitor, with no window; an urgent one stays whatever time it asks for
    notify(&bus, "direita", 200, 2);
    let avisos = koemawm.run_until(&mut shell, "an Aviso on the right", |k, _| k.avisos_when(1));
    let Rectangle { loc, size } = avisos[0].geometry;
    assert_eq!(avisos[0].monitor, 1, "the pointer's monitor");
    assert_eq!(
        (size.w, loc.x + size.w, loc.y + size.h),
        (360, right.0 - GAP, right.1 - 48 - GAP),
        "in the bottom right corner, above the bar"
    );
    assert_eq!(
        avisos[0].layer,
        Layer::Top,
        "behind a fullscreen window, as the bar"
    );
    assert_eq!(
        avisos[0].keyboard,
        KeyboardInteractivity::None,
        "never with the keyboard"
    );
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.avisos().len(), 1, "the urgent one stays");
    // a screen reader has the app and the title as the surface's name, the urgency in words
    // and the button by what it does
    koemawm.run_until(&mut shell, "the Aviso in the accessibility tree", |_, _| {
        let aviso = seen.screen().window("Teste: direita");
        let labels = aviso.names("label");
        (["direita", "o corpo", "Urgente"]
            .iter()
            .all(|text| labels.contains(text))
            && aviso.find("button", "Dispensar").is_some())
        .then_some(())
    });

    // on the active window's monitor, wherever the pointer is
    let time = koemawm.time();
    koemawm.state.pointer_motion((100.0, 100.0).into(), time);
    let mut window = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Teste", "Janela");
    let time = koemawm.time();
    koemawm
        .state
        .pointer_motion((f64::from(left.0) + 100.0, 100.0).into(), time);
    koemawm.idle(&mut shell);
    let first = notify(&bus, "esquerda", 0, 1).join().unwrap();
    let avisos = koemawm.run_until(&mut shell, "an Aviso on the left", |k, _| k.avisos_when(2));
    let Rectangle { loc, size } = avisos[0].geometry;
    assert_eq!(avisos[0].monitor, 0, "the active window's monitor");
    assert_eq!(
        (loc.x + size.w, loc.y + size.h),
        (left.0 - GAP, left.1 - 48 - GAP)
    );
    // replaced by one with a picture and a title of two lines: the same Aviso, taller, in place
    let picture = concat!(env!("CARGO_MANIFEST_DIR"), "/themes/koema-escuro-start.svg").to_owned();
    let longer = "esquerda, agora com um título comprido, que não cabe numa linha só do Aviso";
    assert_eq!(
        notify_as(&bus, first, picture, longer, 0, 1).join().unwrap(),
        first
    );
    koemawm.run_until(&mut shell, "the Aviso grows where it is", |k, _| {
        let avisos = k.avisos_when(2)?;
        let now = avisos[0].geometry;
        (now.size.h > size.h && now.loc.y + now.size.h == loc.y + size.h && now.size.w == size.w)
            .then_some(())
    });
    let now: Vec<_> = koemawm
        .outputs
        .iter()
        .map(|o| koemawm.state.usable_area(o))
        .collect();
    assert_eq!(
        now, usable,
        "an Aviso reserves no room: the windows stay where they are"
    );
    // whoever is typing goes on typing
    koemawm.type_text("a");
    assert_eq!(
        window.sync(&mut koemawm, &mut shell).keys,
        [30],
        "the key reaches the window"
    );

    // three at most: the fourth waits; each above the one under it
    notify(&bus, "três", 0, 1);
    koemawm.run_until(&mut shell, "a third Aviso", |k, _| k.avisos_when(3));
    notify(&bus, "quatro", 0, 1).join().unwrap();
    koemawm.idle(&mut shell);
    let avisos = koemawm.avisos();
    assert_eq!(avisos.len(), 3, "the fourth waits");
    let on_left: Vec<_> = avisos.iter().filter(|aviso| aviso.monitor == 0).collect();
    assert_eq!(on_left.len(), 2);
    assert_eq!(
        on_left[1].geometry.loc.y + on_left[1].geometry.size.h,
        on_left[0].geometry.loc.y - GAP,
        "stacked upwards"
    );

    // the faixa de erros comes: the Avisos go above it
    std::fs::write(config.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 0\n").unwrap();
    koemawm.state.load_config(&config);
    koemawm.run_until(&mut shell, "the Avisos right above the faixa de erros", |k, s| {
        let strips = k.error_strips(s)?;
        let avisos = k.avisos_when(3)?;
        let above = |aviso: &Aviso| {
            aviso.geometry.loc.y + aviso.geometry.size.h == strips[aviso.monitor].geometry.loc.y - GAP
        };
        (above(&avisos[0]) && above(avisos.iter().find(|aviso| aviso.monitor == 1)?)).then_some(())
    });

    // its button dismisses the one on the right; the one that waited comes, where the user is
    let urgent = koemawm
        .avisos()
        .into_iter()
        .find(|aviso| aviso.monitor == 1)
        .unwrap()
        .geometry;
    let button = (
        f64::from(left.0 + urgent.loc.x + urgent.size.w - 22),
        f64::from(urgent.loc.y + 22),
    );
    koemawm.click_until(&mut shell, button, "the one that waited comes in", |k| {
        let avisos = k.avisos();
        avisos.len() == 3 && avisos.iter().all(|aviso| aviso.monitor == 0)
    });
    assert_eq!(
        window.sync(&mut koemawm, &mut shell).keys,
        [30],
        "nothing typed meanwhile"
    );
    assert!(window.events.keyboard, "the window still has the keyboard");

    // their monitor goes: they show again on the one that is left
    let gone = koemawm.outputs[0].clone();
    koemawm.remove_monitor(&gone);
    koemawm.run_until(&mut shell, "the Avisos on the monitor left", |k, _| {
        (k.outputs.len() == 1).then_some(())?;
        k.avisos_when(3)
    });
}

/// An app on `bus` sends an urgent notification with a default action and the action `ok`, and
/// waits until it hears the notification ended: every signal it heard, in order, as the
/// signal's name and the text it carries.
fn notify_with_actions(bus: &Bus, summary: &'static str) -> thread::JoinHandle<Vec<(String, String)>> {
    notify_with(bus, summary, vec!["default", "Abrir", "ok", "Certo"])
}

/// As [`notify_with_actions`], with `actions` as the app sends them: each key, then its label.
fn notify_with(
    bus: &Bus,
    summary: &'static str,
    actions: Vec<&'static str>,
) -> thread::JoinHandle<Vec<(String, String)>> {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let app = bus.connect();
    thread::spawn(move || {
        let context = glib::MainContext::new();
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let put = heard.clone();
        context
            .with_thread_default(|| {
                // heard on this thread's context
                let _kept = app.subscribe_to_signal(
                    None,
                    Some(NAME),
                    None,
                    Some("/org/freedesktop/Notifications"),
                    None,
                    gio::DBusSignalFlags::NONE,
                    move |signal| {
                        let text = signal.parameters.get::<(u32, String)>().map(|(_, text)| text);
                        put.borrow_mut()
                            .push((signal.signal_name.to_owned(), text.unwrap_or_default()));
                    },
                );
                let hints = std::collections::HashMap::from([("urgency", 2u8.to_variant())]);
                let args = ("Avisador", 0u32, "", summary, "o corpo", actions, hints, 0);
                app.call_sync(
                    Some(NAME),
                    "/org/freedesktop/Notifications",
                    NAME,
                    "Notify",
                    Some(&args.to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    10_000,
                    None::<&gio::Cancellable>,
                )
                .unwrap();
                let deadline = Instant::now() + TIMEOUT;
                let ended =
                    |heard: &[(String, String)]| heard.iter().any(|(name, _)| name == "NotificationClosed");
                while !ended(&heard.borrow()) && Instant::now() < deadline {
                    while context.iteration(false) {}
                    thread::sleep(Duration::from_millis(5));
                }
            })
            .unwrap();
        heard.take()
    })
}

/// The Abrir of the "Disco conectado" Aviso did nothing when
/// the same drive had been plugged before (the old Aviso stayed, its id forgotten). Now the old
/// one goes with the drive, one Aviso is there after the second plug, and the click on its button
/// (through the accessibility tree) reaches UDisks2 as a `Mount`. The mount is refused by the
/// fake, so the opener is never reached: no file manager starts.
#[test]
fn the_abrir_of_the_disco_conectado_aviso_works_when_the_drive_was_plugged_before() {
    use private_udisks::{Udisks, block, block_path, drive_path, stick};
    let runtime_dir = runtime_dir("avisos-disco");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-disco");
    let probe = bus.connect();
    let system = Bus::system(&runtime_dir);
    let udisks = Udisks::start(&system.address, Vec::new());
    udisks.script.lock().unwrap().mount_fails = Some("org.freedesktop.UDisks2.Error.DeviceBusy".to_owned());
    let seen = Seen::start("avisos-disco");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    // the first list of UDisks2 read: what is in it is not told of
    koemawm.idle(&mut shell);
    let plug = || {
        udisks.service.add(&drive_path("pen"), stick());
        udisks
            .service
            .add(&block_path("pen1"), block("pen", "PENDRIVE1", false, false));
    };
    plug();
    let first = Instant::now();
    koemawm.run_until(&mut shell, "the Aviso", |k, _| k.avisos_when(1));
    // taken out and plugged again, the first Aviso still there to be seen
    udisks.service.remove(&block_path("pen1"));
    udisks.service.remove(&drive_path("pen"));
    plug();
    koemawm.idle(&mut shell);
    assert!(
        first.elapsed() < Duration::from_secs(4),
        "the first Aviso's time is not over"
    );
    assert_eq!(
        koemawm.avisos().len(),
        1,
        "the old one went with the drive: {}",
        seen.screen().dump()
    );
    let abrir = || {
        (seen.screen().window("Koema Shell: Disco conectado"))
            .find("button", "Abrir")
            .cloned()
    };
    seen.click(&abrir().expect("the button"));
    let mount = format!("{} Mount", block_path("pen1"));
    koemawm.run_until(&mut shell, "the Mount call reaches UDisks2", |_, _| {
        udisks.service.calls().contains(&mount).then_some(())
    });
}

/// The actions an app sends are buttons of the Aviso, and a click on the
/// Aviso itself is the default one. The app hears a token of the shell's and then the action,
/// the Aviso goes, and with the token the app's window comes to the Área the user is on.
#[test]
fn a_click_on_an_aviso_or_on_its_button_reaches_the_app_with_a_token_that_brings_its_window() {
    let runtime_dir = runtime_dir("avisos-acoes");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-acoes");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let seen = Seen::start("avisos-acoes");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    // the app's window, left on another Área
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Avisador", "Avisador");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.chord(&[56, 29, 32]); // Alt + Ctrl + D: a new Área, shown
    koemawm.idle(&mut shell);
    assert!(!koemawm.state.space.elements().any(|w| w == &window));

    // the button of an action
    let heard = notify_with_actions(&bus, "com botão");
    let aviso = koemawm.run_until(&mut shell, "an Aviso", |k, _| k.avisos_when(1))[0].geometry;
    koemawm.run_until(
        &mut shell,
        "its button, by its name, and none for the default action",
        |_, _| {
            let aviso = seen.screen().window("Avisador: com botão");
            let buttons = aviso.names("button");
            (buttons.contains(&"Certo") && !buttons.contains(&"Abrir")).then_some(())
        },
    );
    // alone in its row, at the bottom of the Aviso
    let button = (
        f64::from(aviso.loc.x + aviso.size.w / 2),
        f64::from(aviso.loc.y + aviso.size.h - 26),
    );
    koemawm.click_until(&mut shell, button, "the Aviso goes with the action", |k| {
        k.avisos().is_empty()
    });
    let heard = heard.join().unwrap();
    let names: Vec<_> = heard
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    assert_eq!(
        (names[0].0, &names[1..]),
        (
            "ActivationToken",
            &[("ActionInvoked", "ok"), ("NotificationClosed", "")][..]
        ),
        "the token, then the action, then its end"
    );

    // a click on the Aviso itself: the default action, and its token brings the window here
    let heard = notify_with_actions(&bus, "com clique");
    let aviso = koemawm.run_until(&mut shell, "an Aviso", |k, _| k.avisos_when(1))[0].geometry;
    let body = (
        f64::from(aviso.loc.x + aviso.size.w / 2),
        f64::from(aviso.loc.y + 40),
    );
    koemawm.click_until(&mut shell, body, "the Aviso goes with the click", |k| {
        k.avisos().is_empty()
    });
    let heard = heard.join().unwrap();
    assert_eq!(heard[1], ("ActionInvoked".to_owned(), "default".to_owned()));
    let (signal, token) = heard[0].clone();
    assert_eq!(signal, "ActivationToken");
    app.activate(&mut koemawm, &mut shell, &token);
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    assert!(
        koemawm.state.space.elements().any(|w| w == &window),
        "it came to the user"
    );
    let output = koemawm.state.space.outputs().next().unwrap().clone();
    assert_eq!(
        koemawm.state.workspaces[&output].visible, 1,
        "the user stays where they are"
    );

    // the button that dismisses is no click on the Aviso: the app hears of no action; and an app
    // that sends many actions gets three buttons, in an Aviso no wider
    let many = [
        "a",
        "Um",
        "b",
        "Dois",
        "c",
        "Três",
        "d",
        "Quatro",
        "e",
        "Cinco e mais um nome comprido",
    ];
    let heard = notify_with(&bus, "dispensado", many.to_vec());
    let aviso = koemawm.run_until(&mut shell, "an Aviso", |k, _| k.avisos_when(1))[0].geometry;
    assert_eq!(aviso.size.w, 360);
    koemawm.run_until(&mut shell, "three buttons of actions", |_, _| {
        let buttons = seen.screen().window("Avisador: dispensado");
        (buttons.names("button") == ["Dispensar", "Um", "Dois", "Três"]).then_some(())
    });
    let dismiss = (
        f64::from(aviso.loc.x + aviso.size.w - 22),
        f64::from(aviso.loc.y + 22),
    );
    koemawm.click_until(&mut shell, dismiss, "the Aviso goes", |k| k.avisos().is_empty());
    assert_eq!(
        heard.join().unwrap(),
        [("NotificationClosed".to_owned(), String::new())]
    );
}

/// The Painel the clock opens has the Histórico de notificações above the
/// calendar. It says who else answers for the notifications, or that there is none; lists them
/// from when they arrive, while it is open too; never changes its width and stays on the bar;
/// scrolls a long list; is reached from the keyboard; and is emptied by its button.
#[test]
fn the_calendar_painel_lists_the_notifications_above_the_calendar() {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_SPACE: u32 = 57;
    let runtime_dir = runtime_dir("historico");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-historico");
    let probe = bus.connect();
    // another program answers for the notifications, at first
    let other = bus.connect();
    let asked = other.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(NAME, 0u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    );
    assert_eq!(asked.unwrap().get::<(u32,)>(), Some((1,)));
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let seen = Seen::start("historico");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the strip says another program answers", |k, s| {
        k.error_strips(s)
    });
    let painel = || seen.screen().window("Calendário do monitor headless-1");
    let other_answers = "As notificações são mostradas por outro programa, não pelo Koema Shell.";
    let none = "Nenhuma notificação";
    let clock = (f64::from(size.0) - 30.0, f64::from(size.1) - 24.0);

    koemawm.press_and_release(clock);
    let with_other = koemawm.run_until(&mut shell, "the Painel says who answers", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (painel().says(other_answers) && painel().find("button", "Limpar").is_none()).then_some(panel)
    });
    // Its switch is dimmed meanwhile, and says why
    let switch = painel()
        .find("switch", "Não perturbe")
        .cloned()
        .expect("the switch");
    assert!(!switch.sensitive && !switch.chosen);
    assert_eq!(seen.description(&switch), other_answers);
    // the other program goes: the Painel, still open, says there is none
    other.close_sync(None::<&gio::Cancellable>).unwrap();
    let empty = koemawm.run_until(&mut shell, "the Painel says there is none", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        // shorter too: the words change before koemaWM has the Painel at its new height, and
        // the height with the other program's two lines would pass for the empty one
        (owner(&probe, NAME).is_some()
            && k.no_error_strip()
            && painel().says(none)
            && panel.geometry.size.h < with_other.geometry.size.h)
            .then_some(panel)
    });
    let width = empty.geometry.size.w;
    assert_eq!(
        with_other.geometry.size.w, width,
        "the same width, whatever it says"
    );
    let corner = |panel: &Panel| {
        (
            panel.geometry.loc.x + panel.geometry.size.w,
            panel.geometry.loc.y + panel.geometry.size.h,
        )
    };
    assert_eq!(
        corner(&empty),
        (size.0, size.1 - 48),
        "by the clock, right above the bar"
    );

    // one arrives while the Painel is open, with a title that has nowhere to break
    let long = "Umtítulocompridosemnenhumespaçoparaquebrarquenãopodealargaropainel";
    let heard = notify_with(&bus, long, vec!["default", "Ver"]);
    // its Aviso first: the shell waits for koemaWM to show it, and reading the shell's
    // accessibility tree meanwhile would hold this thread, which is koemaWM
    koemawm.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
    let one = koemawm.run_until(&mut shell, "its entry, with the Painel grown upwards", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        let entry = painel();
        (entry.says(long)
            && entry.says("Avisador")
            && entry.find("button", "Limpar").is_some()
            && !entry.says(none)
            && panel.geometry.size.h > empty.geometry.size.h)
            .then_some(panel)
    });
    assert_eq!((one.geometry.size.w, corner(&one)), (width, corner(&empty)));

    // from the calendar, where the keyboard starts, one step back is the entry's last button,
    // the one of the default action: the app hears it, with a token, and the entry goes
    koemawm.chord(&[KEY_LEFTSHIFT, KEY_TAB]);
    koemawm.type_key(KEY_SPACE);
    // the app's side first: the shell asks koemaWM for the token, and reading its accessibility
    // tree meanwhile would hold this thread, which is koemaWM
    koemawm.run_until(&mut shell, "the app hears of it", |_, _| {
        heard.is_finished().then_some(())
    });
    koemawm.run_until(&mut shell, "the entry goes with its action", |k, s| {
        k.panel_with_the_keyboard(s).filter(|_| painel().says(none))
    });
    let heard = heard.join().unwrap();
    let names: Vec<_> = heard
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    assert_eq!(
        (names[0].0, &names[1..]),
        (
            "ActivationToken",
            &[("ActionInvoked", "default"), ("NotificationClosed", "")][..]
        )
    );

    // many, come with the Painel closed: the list scrolls, and the Painel, calendar and all,
    // stays on the monitor
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    // sent while koemaWM runs: the shell answers one only after koemaWM showed the Aviso of
    // the one before
    let sent: Vec<_> = (0..30).map(|_| notify(&bus, "mais uma", 1, 1)).collect();
    koemawm.run_until(&mut shell, "the thirty sent", |_, _| {
        sent.iter().all(|sent| sent.is_finished()).then_some(())
    });
    // every Aviso came and went: none for a whole while
    let mut quiet = false;
    while !quiet {
        koemawm.idle(&mut shell);
        quiet = koemawm.avisos().is_empty();
    }
    koemawm.press_and_release(clock);
    let many = koemawm.run_until(&mut shell, "thirty entries", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (painel()
            .names("label")
            .iter()
            .filter(|label| **label == "mais uma")
            .count()
            == 30)
            .then_some(panel)
    });
    koemawm.idle(&mut shell);
    let many = koemawm.panel_with_the_keyboard(&shell).unwrap_or(many);
    assert_eq!((many.geometry.size.w, corner(&many)), (width, corner(&empty)));
    assert!(
        many.geometry.loc.y > 0 && many.geometry.size.h < empty.geometry.size.h + 400,
        "the list scrolls rather than grow: {:?}",
        many.geometry
    );
    assert!(
        painel().find("button", "Hoje").is_some(),
        "the calendar is still there"
    );

    // its button empties it, clicked with the pointer
    // where the button is as the shell has it now, not as the Painel looked a moment ago: a
    // slow shell may still be laying the thirty out, and the button moves with them
    let limpar = koemawm.run_until(&mut shell, "its button's place", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        let (x, y, w, h) = seen.place(painel().find("button", "Limpar")?)?;
        eprintln!(
            "limpar {:?} vs {:?}",
            (x + w / 2, y + h / 2),
            (panel.geometry.size.w - 45, 59)
        );
        Some((
            f64::from(panel.geometry.loc.x + x + w / 2),
            f64::from(panel.geometry.loc.y + y + h / 2),
        ))
    });
    koemawm.press_and_release(limpar);
    let mut was = None;
    let emptied = koemawm.run_until(&mut shell, "emptied", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        let now = painel();
        let state = (
            now.says(none),
            now.names("label")
                .iter()
                .filter(|label| **label == "mais uma")
                .count(),
            panel.geometry.size.h,
        );
        if was != Some(state) {
            // what a failure here needs: (none shown, entries left, height)
            eprintln!("emptied? {state:?}, the empty height {}", empty.geometry.size.h);
            was = Some(state);
        }
        (state.0 && panel.geometry.size.h == empty.geometry.size.h).then_some(panel)
    });
    assert_eq!(
        (emptied.geometry.size.w, corner(&emptied)),
        (width, corner(&empty))
    );

    // The switch, clicked right after at its new place, turns (a click by hand
    // there did not)
    koemawm.idle(&mut shell);
    let switch = (
        f64::from(emptied.geometry.loc.x + emptied.geometry.size.w - 36),
        f64::from(emptied.geometry.loc.y + 25),
    );
    koemawm.press_and_release(switch);
    koemawm.run_until(&mut shell, "the Não perturbe on", |_, _| {
        painel()
            .find("switch", "Não perturbe")
            .is_some_and(|switch| switch.chosen)
            .then_some(())
    });

    // and Esc closes it, as before
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
}

/// Avisos dismissed one after the other with the pointer left where it is,
/// each sliding under it as the one below goes.
#[test]
fn avisos_are_dismissed_one_by_one_with_the_pointer_still() {
    let runtime_dir = runtime_dir("avisos-um-a-um");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-avisos-um-a-um");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), None);
    koemawm.run_until(&mut shell, "the bar, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    for _ in 0..3 {
        notify(&bus, "urgente", 0, 2);
    }
    let bottom = koemawm.run_until(&mut shell, "three Avisos", |k, _| k.avisos_when(3))[0].geometry;
    koemawm.idle(&mut shell);
    // the X of the bottom one
    let x = (
        f64::from(bottom.loc.x + bottom.size.w - 23),
        f64::from(bottom.loc.y + 22),
    );
    koemawm.press_and_release(x);
    koemawm.run_until(&mut shell, "two Avisos", |k, _| k.avisos_when(2));
    for left in [1, 0] {
        koemawm.idle(&mut shell);
        // no motion: the pointer is where it was
        let time = koemawm.time();
        koemawm.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        koemawm
            .state
            .pointer_button(BTN_LEFT, ButtonState::Released, time);
        koemawm.run_until(&mut shell, "one Aviso fewer", |k, _| {
            (k.avisos().len() == left).then_some(())
        });
    }
}

/// The switch at the top of the calendar Painel keeps the Avisos that are
/// not urgent off, and so does a window in tela cheia in front, over which an urgent Aviso
/// shows and takes clicks.
#[test]
fn the_nao_perturbe_and_a_window_in_tela_cheia_keep_ordinary_avisos_off_and_an_urgent_one_shows() {
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir("nao-perturbe");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-nao-perturbe");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let seen = Seen::start("nao-perturbe");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Filme", "Filme");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    let painel = || seen.screen().window("Calendário do monitor headless-1");
    let clock = (f64::from(size.0) - 30.0, f64::from(size.1) - 24.0);

    // the switch, at the right of the Painel's first row
    koemawm.press_and_release(clock);
    let panel = koemawm.run_until(&mut shell, "the Painel with its switch", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (painel().says("Não perturbe") && painel().find("switch", "Não perturbe").is_some()).then_some(panel)
    });
    // where it is now: the Painel grows upwards with its Histórico
    let switch = |k: &Koemawm, s: &ShellSupervisor| {
        let panel = k.panel_with_the_keyboard(s).expect("the Painel is open").geometry;
        (
            f64::from(panel.loc.x + panel.size.w - 12 - 24),
            f64::from(panel.loc.y + 12 + 13),
        )
    };
    assert!(panel.geometry.size.h > 100);
    let at = switch(&koemawm, &shell);
    koemawm.click(&mut shell, at);
    // on: an ordinary one goes to the Histórico alone; the urgent one shows
    notify(&bus, "calada", 0, 1).join().unwrap();
    notify(&bus, "urgente", 0, 2);
    koemawm.run_until(&mut shell, "the urgent one's Aviso", |k, _| k.avisos_when(1));
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.avisos().len(), 1, "none for the ordinary one");
    koemawm.run_until(&mut shell, "both in the Histórico", |_, _| {
        (painel().says("calada") && painel().says("urgente")).then_some(())
    });
    // off: the next ordinary one shows; on again: it leaves the screen, the urgent one stays
    koemawm.idle(&mut shell);
    let at = switch(&koemawm, &shell);
    koemawm.click(&mut shell, at);
    notify(&bus, "volta", 0, 1);
    koemawm.run_until(&mut shell, "the ordinary one's Aviso", |k, _| k.avisos_when(2));
    koemawm.idle(&mut shell);
    let at = switch(&koemawm, &shell);
    koemawm.click(&mut shell, at);
    koemawm.run_until(&mut shell, "only the urgent Aviso", |k, _| k.avisos_when(1));
    let at = switch(&koemawm, &shell);
    koemawm.click(&mut shell, at);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| {
        k.no_panel(s, Some(&window))
    });

    // the window goes into tela cheia, in front of the bar
    app.toplevel.set_fullscreen(None);
    app.sync(&mut koemawm, &mut shell);
    assert_eq!(koemawm.state.fullscreen_on(&output), Some(window.clone()));
    // the urgent Aviso that was there goes over it
    let over = |k: &Koemawm, count: usize| {
        k.avisos_when(count)
            .filter(|avisos| avisos.iter().all(|aviso| aviso.layer == Layer::Overlay))
    };
    koemawm.run_until(&mut shell, "the urgent Aviso over the window", |k, _| over(k, 1));
    notify(&bus, "no filme", 0, 1).join().unwrap();
    notify(&bus, "urgente no filme", 0, 2);
    let avisos = koemawm.run_until(
        &mut shell,
        "the urgent one that arrives, over the window",
        |k, _| over(k, 2),
    );
    koemawm.idle(&mut shell);
    assert_eq!(
        koemawm.avisos().len(),
        2,
        "none for the ordinary one, here or elsewhere"
    );
    // it takes the click: its button dismisses it
    let first = avisos[0].geometry;
    let button = (
        f64::from(first.loc.x + first.size.w - 22),
        f64::from(first.loc.y + 22),
    );
    let window_surface = window.toplevel().map(|toplevel| toplevel.wl_surface().clone());
    assert_ne!(
        koemawm
            .state
            .surface_under(button.into())
            .map(|(surface, _)| surface),
        window_surface,
        "the Aviso, not the window in tela cheia, is under the pointer"
    );
    koemawm.click_until(&mut shell, button, "the Aviso dismissed", |k| {
        k.avisos().len() == 1
    });

    // out of tela cheia: the Aviso goes back under the windows' layer, and those that arrive
    // show again; the one kept off does not come back
    app.toplevel.unset_fullscreen();
    app.sync(&mut koemawm, &mut shell);
    assert_eq!(koemawm.state.fullscreen_on(&output), None);
    koemawm.run_until(&mut shell, "the Aviso back on its layer", |k, _| {
        k.avisos_when(1).filter(|avisos| avisos[0].layer == Layer::Top)
    });
    notify(&bus, "depois do filme", 0, 1);
    koemawm.run_until(&mut shell, "an ordinary Aviso again", |k, _| k.avisos_when(2));
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.avisos().len(), 2);
}

/// The Ilha's two Widgets of the Notificações. The count shows how many the
/// Histórico holds and is gone with none; the Não perturbe shows its state and a click turns it
/// on and off, the switch of the calendar Painel going along; both are dimmed, saying why, while
/// another program answers for the notifications.
#[test]
fn the_ilhas_count_of_notifications_and_nao_perturbe_follow_the_service_and_a_click_switches() {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir("ilha-notificacoes");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"notifications\", \"do_not_disturb\"]\n",
    );
    let bus = Bus::start("with-koemawm-ilha-notificacoes");
    let probe = bus.connect();
    let other = bus.connect();
    let asked = other.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(NAME, 0u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    );
    assert_eq!(asked.unwrap().get::<(u32,)>(), Some((1,)));
    let seen = Seen::start("ilha-notificacoes");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let quiet = || bar().find("toggle button", "Não perturbe").cloned();
    let count = || bar().find("button", "Notificações").cloned();
    let other_answers = "As notificações são mostradas por outro programa, não pelo Koema Shell.";

    // another program answers: both dimmed, saying why
    koemawm.run_until(&mut shell, "the strip says another program answers", |k, s| {
        k.error_strips(s)
    });
    let (dimmed, counted) = koemawm.run_until(&mut shell, "the two Widgets", |_, _| quiet().zip(count()));
    assert!(
        !dimmed.sensitive && !dimmed.chosen && !counted.sensitive,
        "{}",
        bar().dump()
    );
    assert_eq!(seen.description(&dimmed), other_answers);
    assert_eq!(seen.description(&counted), other_answers);
    assert_eq!(bar().names("label"), [""; 0], "no number");

    // the Koema Shell answers: the Não perturbe is there, off; nothing to count, no count
    other.close_sync(None::<&gio::Cancellable>).unwrap();
    koemawm.run_until(&mut shell, "the Não perturbe to click, and no count", |k, _| {
        (owner(&probe, NAME).is_some() && k.no_error_strip()).then_some(())?;
        (quiet()?.sensitive && count().is_none()).then_some(())
    });
    assert_eq!(seen.description(&quiet().unwrap()), "Não perturbe: desligado");

    // each Notificação that arrives is counted
    for (summary, counted) in [("uma", "1"), ("duas", "2")] {
        notify(&bus, summary, 0, 1);
        let on_screen: usize = counted.parse().unwrap();
        koemawm.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(on_screen));
        koemawm.run_until(&mut shell, "the count", |_, _| {
            (bar().names("label") == [counted]).then_some(())
        });
    }
    assert_eq!(seen.description(&count().unwrap()), "2 notificações");

    // a click turns the Não perturbe on: the Avisos leave, the count stays
    seen.click(&quiet().unwrap());
    koemawm.run_until(&mut shell, "the Avisos gone", |k, _| k.avisos_when(0));
    koemawm.run_until(&mut shell, "the Widget pressed", |_, _| {
        quiet().filter(|quiet| quiet.chosen && bar().names("label") == ["2"])
    });
    assert_eq!(seen.description(&quiet().unwrap()), "Não perturbe: ligado");
    notify(&bus, "calada", 0, 1).join().unwrap();
    koemawm.run_until(&mut shell, "counted, with no Aviso", |k, _| {
        (k.avisos().is_empty() && bar().names("label") == ["3"]).then_some(())
    });

    // the switch of the calendar Painel goes along, and the Widget with it
    let painel = || seen.screen().window("Calendário do monitor headless-1");
    let switch = || painel().find("switch", "Não perturbe").cloned();
    koemawm.press_and_release((f64::from(size.0) - 30.0, f64::from(size.1) - 24.0));
    let panel = koemawm.run_until(&mut shell, "the Painel, its switch on", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        switch().filter(|switch| switch.chosen).map(|_| panel)
    });
    let at = (
        f64::from(panel.geometry.loc.x + panel.geometry.size.w - 12 - 24),
        f64::from(panel.geometry.loc.y + 12 + 13),
    );
    koemawm.click(&mut shell, at);
    koemawm.run_until(&mut shell, "both off", |_, _| {
        (!switch()?.chosen && !quiet()?.chosen).then_some(())
    });
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    notify(&bus, "volta", 0, 1);
    koemawm.run_until(&mut shell, "an Aviso again", |k, _| k.avisos_when(1));
    koemawm.run_until(&mut shell, "counted", |_, _| {
        (bar().names("label") == ["4"]).then_some(())
    });
}

/// A real sender. libnotify's `notify-send`, on the test's bus, sends a
/// notification with two actions and waits; a click on a button of the Aviso reaches it, which
/// prints the action's key. Skipped where `notify-send` is not installed.
#[test]
fn notify_send_gets_an_aviso_and_hears_the_button_clicked() {
    let installed = std::process::Command::new("notify-send")
        .arg("--version")
        .output();
    if installed.is_err() {
        eprintln!("notify-send is not installed: skipped");
        return;
    }
    let runtime_dir = runtime_dir("notify-send");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-notify-send");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let seen = Seen::start("notify-send");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let sender = std::process::Command::new("notify-send")
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .args(["-a", "Remetente", "-u", "critical", "-i", "dialog-information"])
        .args([
            "-A",
            "sim=Aceitar",
            "-A",
            "nao=Recusar",
            "O título",
            "O <b>corpo</b> da notificação",
        ])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let aviso = koemawm.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1))[0].geometry;
    koemawm.run_until(&mut shell, "what it sent, read by name", |_, _| {
        let aviso = seen.screen().window("Remetente: O título");
        (aviso.says("O corpo da notificação") && aviso.names("button") == ["Dispensar", "Aceitar", "Recusar"])
            .then_some(())
    });
    // the first of the two buttons, which share the row at the bottom of the Aviso
    let button = (
        f64::from(aviso.loc.x + aviso.size.w / 2 - 60),
        f64::from(aviso.loc.y + aviso.size.h - 26),
    );
    koemawm.click_until(&mut shell, button, "the Aviso goes with the action", |k| {
        k.avisos().is_empty()
    });
    let output = sender.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "sim",
        "the key of the button clicked"
    );
}

/// The shell the tests start has a home of its own, and its caches and state there: nothing of
/// the user's home reaches it or is written to.
#[test]
fn the_shell_started_by_the_tests_has_a_home_of_its_own() {
    let runtime_dir = runtime_dir("home");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the wallpaper", |k, s| {
        k.wallpapers_over(s, &[(1280, 720)])
    });
    let environ = std::fs::read(format!("/proc/{}/environ", shell.pid().unwrap())).unwrap();
    let var = |name: &str| {
        let prefix = format!("{name}=");
        (environ.split(|&b| b == 0))
            .find_map(|var| var.strip_prefix(prefix.as_bytes()))
            .map(|value| PathBuf::from(String::from_utf8_lossy(value).into_owned()))
    };
    let home = runtime_dir.join("home");
    assert_eq!(var("HOME"), Some(home.clone()));
    let cache = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    assert_eq!(var("XDG_CACHE_HOME"), Some(cache));
    assert_eq!(var("XDG_STATE_HOME"), Some(home.join(".local/state")));
}

/// The calendar Painel, as every Painel behaves, with real GTK and
/// gtk4-layer-shell clicked and typed at through koemaWM.
#[test]
fn the_calendar_painel_opens_by_its_clock_with_the_keyboard_and_closes() {
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir("painel");
    pin(&runtime_dir, &[]);
    // A wallpaper image bigger than either monitor, which must not grow
    // its surface; a click on it, on the desktop, still closes the Painel (at the end)
    let image = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/wallpaper.png");
    std::fs::write(
        runtime_dir.join("config/koema/appearance.toml"),
        format!("[wallpaper]\nimage = \"{}\"\n", image.display()),
    )
    .unwrap();
    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    let right = (1024, 768);
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", right);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "a bar on each monitor", |k, s| k.bars_with_blur(s, 3));
    koemawm.run_until(
        &mut shell,
        "a wallpaper on each monitor, the size of the monitor and not of the image",
        |k, s| k.wallpapers_over(s, &[left, right]),
    );
    assert_eq!(koemawm.wallpaper_zones(), [ExclusiveZone::DontCare; 2]);
    // a window with the keyboard, which the Painel gives it back to
    let _app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window.clone(), (100, 100), false);
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    let on_window = (150.0, 150.0);
    // its icon is alone right of the centre of each bar, after the Menu Iniciar button; the
    // clock is at the right end of each bar, which is 48 high
    let left_icon = (f64::from(left.0) / 2.0 + ICON, f64::from(left.1) - 24.0);
    let left_clock = (f64::from(left.0) - 30.0, f64::from(left.1) - 24.0);
    let right_clock = (f64::from(left.0 + right.0) - 30.0, f64::from(right.1) - 24.0);

    koemawm.press_and_release(left_clock);
    // KoemaWM is told the clock's place before the Painel shows
    let origin = koemawm.run_until(&mut shell, "the Painel's first buffer", |k, s| {
        k.origin_when_shown(s)
    });
    let origin = origin.expect("the clock's place, told before the Painel's first buffer");
    let left_bar = Rectangle::new((0, left.1 - 48).into(), (left.0, 48).into());
    assert!(
        left_bar.contains_rect(origin) && origin.contains(to_point(left_clock)),
        "{origin:?} is the clicked clock, on its bar"
    );
    let panel = koemawm.run_until(&mut shell, "the Painel with the keyboard", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(panel.origin, Some(origin), "kept while the Painel is open");
    assert_eq!(panel.monitor, 0, "on the clicked bar's monitor");
    assert_eq!(panel.layer, Layer::Top, "over the windows");
    let Rectangle { loc, size } = panel.geometry;
    assert!(size.w > 100 && size.h > 100, "a calendar's size: {size:?}");
    assert_eq!(
        (loc.x + size.w, loc.y + size.h),
        (left.0, left.1 - 48),
        "right above the bar, by the clock at its right end, and not off the monitor"
    );
    assert_eq!(
        panel.blur,
        Some(BlurParams {
            region: Rectangle::from_size(size),
            corner_radius: 12,
            strength: 3,
        }),
        "Koema Escuro's Desfoque for .calendar-panel, behind its rounded corners"
    );
    assert_eq!(
        panel.glass,
        Some(builtin_glass(350)),
        "and its Vidro Líquido, with a shadow"
    );

    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes it", |k, s| k.no_panel(s, Some(&window)));

    koemawm.press_and_release(left_clock);
    koemawm.run_until(&mut shell, "a click on the clock opens it again", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koemawm.press_and_release(left_clock);
    koemawm.run_until(&mut shell, "a second click on the clock closes it", |k, s| {
        k.no_panel(s, Some(&window))
    });

    koemawm.press_and_release(left_clock);
    koemawm.run_until(&mut shell, "open", |k, s| k.panel_with_the_keyboard(s));
    koemawm.press_and_release((100.0, f64::from(left.1) - 24.0));
    koemawm.run_until(&mut shell, "a click elsewhere on the bar closes it", |k, s| {
        k.no_panel(s, Some(&window))
    });

    koemawm.press_and_release(left_clock);
    koemawm.run_until(&mut shell, "open", |k, s| k.panel_with_the_keyboard(s));
    koemawm.press_and_release(right_clock);
    let panel = koemawm.run_until(
        &mut shell,
        "the other monitor's clock moves it there: one Painel in the session",
        |k, s| k.panel_with_the_keyboard(s).filter(|p| p.monitor == 1),
    );
    let Rectangle { loc, size } = panel.geometry;
    assert_eq!((loc.x + size.w, loc.y + size.h), (right.0, right.1 - 48));
    let right_bar = Rectangle::new((left.0, right.1 - 48).into(), (right.0, 48).into());
    let origin = panel.origin.expect("told");
    assert!(
        right_bar.contains_rect(origin) && origin.contains(to_point(right_clock)),
        "{origin:?} is that monitor's clock"
    );

    koemawm.press_and_release(on_window);
    koemawm.run_until(
        &mut shell,
        "a click on the window closes it, and the window has the keyboard",
        |k, s| k.no_panel(s, Some(&window)),
    );

    koemawm.press_and_release(left_clock);
    koemawm.run_until(&mut shell, "open", |k, s| k.panel_with_the_keyboard(s));
    koemawm.press_and_release(left_icon);
    koemawm.run_until(
        &mut shell,
        "a click on an app's icon closes it, and reaches the icon, which minimises the window",
        |k, s| (k.panels(s).is_empty() && k.state.is_minimized(&window)).then_some(()),
    );
    koemawm.click_until(&mut shell, left_icon, "the window restored", |k| {
        k.state.focused_window().as_ref() == Some(&window)
    });

    koemawm.press_and_release(left_clock);
    koemawm.run_until(&mut shell, "open", |k, s| k.panel_with_the_keyboard(s));
    koemawm.press_and_release((f64::from(left.0) + 500.0, 100.0));
    koemawm.run_until(
        &mut shell,
        "a click on the desktop closes it, and leaves the keyboard to no one",
        |k, s| k.no_panel(s, None),
    );
}

/// What the shell's surfaces show, read from its accessibility tree on a
/// private bus, each surface by its name, which says what it is and on which monitor.
#[test]
fn the_clock_of_each_bar_reads_through_the_accessibility_tree() {
    let runtime_dir = runtime_dir("seen");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    // an error of koemaWM's file, for the Faixa de erros
    std::fs::write(config.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 0\n").unwrap();
    let seen = Seen::start("shell-seen");
    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", (1024, 768));
    koemawm.state.load_config(&config);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "a bar on each monitor", |k, s| k.bars_with_blur(s, 3));
    koemawm.run_until(&mut shell, "a strip on each monitor", |k, s| k.error_strips(s));
    // koemaWM names its monitors headless-<serial>
    let monitors = ["headless-1", "headless-2"];
    let mut surfaces: Vec<_> = (monitors.iter())
        .flat_map(|monitor| {
            ["Barra de Tarefas", "Faixa de erros", "Papel de parede"]
                .map(|what| format!("{what} do monitor {monitor}"))
        })
        .collect();
    surfaces.sort();
    let names = |screen: &seen::Screen| {
        let mut names: Vec<_> = screen.names("window").into_iter().map(str::to_owned).collect();
        names.sort();
        names
    };
    let screen = koemawm.run_until(&mut shell, "every surface in the tree, by its name", |_, _| {
        let screen = seen.screen();
        (names(&screen) == surfaces).then_some(screen)
    });

    for monitor in monitors {
        let bar = screen.window(&format!("Barra de Tarefas do monitor {monitor}"));
        assert!(bar.find("button", "Menu Iniciar").is_some(), "{}", bar.dump());
        assert!(
            bar.find("button", "Dispensar").is_none(),
            "the strip is a window of its own"
        );
        let strip = screen.window(&format!("Faixa de erros do monitor {monitor}"));
        assert!(strip.find("button", "Dispensar").is_some(), "{}", strip.dump());
    }

    // the time now, read again around each look: the minute may turn in between
    let time = || koema_shell::clock::text(&glib::DateTime::now_local().unwrap(), Clock::default());
    let clocks: Vec<_> = (monitors.iter())
        .map(|monitor| {
            let what = format!("the time on the clock of {monitor}'s bar");
            koemawm.run_until(&mut shell, &what, |_, _| {
                let before = time();
                let bar = seen
                    .screen()
                    .window(&format!("Barra de Tarefas do monitor {monitor}"));
                let after = time();
                (bar.find("button", &before).or_else(|| bar.find("button", &after))).cloned()
            })
        })
        .collect();

    // the clock is a label in the role of a button, pressed by a gesture GTK does not offer as
    // an action: a click through the tree would click nothing
    let click = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| seen.click(&clocks[0])));
    let why = click
        .expect_err("the clock offers no click")
        .downcast::<String>()
        .unwrap();
    assert!(why.contains("clipboard.copy"), "only copying its text: {why}");

    koemawm.press_and_release((f64::from(left.0) - 30.0, f64::from(left.1) - 24.0));
    koemawm.run_until(&mut shell, "the Painel with the keyboard", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    let with_calendar = {
        let mut all = surfaces.clone();
        all.push("Calendário do monitor headless-1".to_owned());
        all.sort();
        all
    };
    koemawm.run_until(
        &mut shell,
        "the calendar Painel in the tree, on its monitor",
        |_, _| (names(&seen.screen()) == with_calendar).then_some(()),
    );
}

#[test]
fn the_temas_strongest_desfoque_is_koemawms() {
    assert_eq!(koema_shell::theme::MAX_BLUR_STEPS, koemawm::blur::MAX_STRENGTH);
}

/// The shell follows koemaWM's window list on GTK's own connection. A
/// window opened after the bars gets an icon on its monitor's bar, and a click on it asks
/// koemaWM to minimise and to restore it; the icon follows the window to another monitor; a
/// restarted shell shows the minimised window again.
#[test]
fn a_click_on_an_open_apps_icon_minimises_and_restores_its_window_on_its_monitors_bar_also_after_a_restart() {
    let runtime_dir = runtime_dir("open-apps");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    koemawm.add_monitor("2", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bars", |k, s| k.bars_with_blur(s, 3));

    // opened after the bars are up: the shell follows the list, not just what it read at start
    let _app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    assert_eq!(
        koemawm.state.focused_window(),
        Some(window.clone()),
        "a new window is active"
    );
    let minimized = |k: &Koemawm| k.state.is_minimized(&window);
    let restored = |k: &Koemawm| !minimized(k) && k.state.focused_window().as_ref() == Some(&window);

    // the one icon, right of the centre of each bar
    let left_icon = (f64::from(size.0) / 2.0 + ICON, f64::from(size.1 - 24));
    let right_icon = (left_icon.0 + f64::from(size.0), left_icon.1);
    koemawm.click_until(
        &mut shell,
        left_icon,
        "the active window minimised by its icon",
        minimized,
    );
    koemawm.click_until(
        &mut shell,
        left_icon,
        "the minimised window restored and active",
        restored,
    );

    koemawm
        .state
        .space
        .map_element(window.clone(), (size.0 + 100, 100), false);
    koemawm.click_until(
        &mut shell,
        right_icon,
        "minimised from the other monitor's bar",
        minimized,
    );
    koemawm.click_until(&mut shell, right_icon, "restored from there", restored);
    koemawm.click(&mut shell, left_icon);
    assert!(
        restored(&koemawm),
        "the first monitor's bar has no icon for it any more"
    );
    koemawm.click_until(&mut shell, right_icon, "minimised again", minimized);

    let first = shell.pid().unwrap();
    // by its pid, never by name: an unrelated `koema-shell` may be running on this machine
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();
    koemawm.run_until(&mut shell, "a restarted shell's bar", |k, s| {
        s.pid()
            .filter(|&pid| pid != first)
            .and_then(|_| k.bars_with_blur(s, 3))
    });
    koemawm.click_until(
        &mut shell,
        right_icon,
        "the restarted shell's icon restores the minimised window",
        restored,
    );

    // a closed window's icon goes: had it stayed, it would be the first of two icons, across
    // the centre, where the next window's icon is when alone
    drop(_app);
    let restarted = shell.pid();
    let _other = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Other", "Outra janela");
    let other = koemawm.state.space.elements().next().unwrap().clone();
    let on_right = koemawm.state.space.element_location(&other).unwrap().x >= size.0;
    let icon = if on_right { right_icon } else { left_icon };
    koemawm.click_until(
        &mut shell,
        (icon.0 - ICON + 10.0, icon.1),
        "the next window minimised",
        |k| k.state.is_minimized(&other),
    );
    assert_eq!(shell.pid(), restarted, "the shell was not restarted");
}

/// With the real shell: a click on a pinned app with no window launches
/// it, and the activation token the shell hands it is one koemaWM grants, by which a window of
/// the app comes in front of the active one, and from another Área to the user's; a token not
/// from the shell does not.
#[test]
fn a_click_on_a_pinned_app_launches_it_with_an_activation_token_koemawm_grants() {
    let runtime_dir = runtime_dir("pinned");
    // the app writes down the token it was launched with
    let token_file = runtime_dir.join("token");
    let script = runtime_dir.join("launched.sh");
    executable_file::write_executable(
        &script,
        format!(
            "#!/bin/sh\nprintf %s \"$XDG_ACTIVATION_TOKEN\" > \"{0}.new\" && mv \"{0}.new\" \"{0}\"\n",
            token_file.display()
        ),
    );
    let app_files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&app_files).unwrap();
    std::fs::write(
        app_files.join("org.koemaos.Launched.desktop"),
        format!(
            // GIO hands a token only to an app that declares it takes one; the shell launches
            // by the new-window action of an app that has it
            "[Desktop Entry]\nType=Application\nName=Lançado\nExec=\"{0}\"\nStartupNotify=true\n\
             Actions=new-window;\n\n[Desktop Action new-window]\nName=Nova janela\nExec=\"{0}\"\n",
            script.display()
        ),
    )
    .unwrap();
    pin(&runtime_dir, &["org.koemaos.Launched.desktop"]);

    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    // the pinned app, alone right of the centre of the bar
    let icon = (f64::from(size.0) / 2.0 + ICON, f64::from(size.1 - 24));
    koemawm.click_until(&mut shell, icon, "the pinned app launched", |_| {
        token_file.exists()
    });
    let token = std::fs::read_to_string(&token_file).unwrap();
    assert!(!token.is_empty(), "launched with a token");
    // And koemaWM was told the icon clicked, with that token
    let origin = koemawm.run_until(&mut shell, "the launch's origin", |k, _| {
        k.state.launch_origin(&token)
    });
    let bar = Rectangle::new((0, size.1 - 48).into(), (size.0, 48).into());
    assert!(
        bar.contains_rect(origin) && origin.contains(to_point(icon)),
        "{origin:?} is the icon clicked"
    );
    // nothing takes it yet ( will): a token's life after it was told, on the test's
    // clock, it is forgotten
    koemawm.state.clock = animation::Clock::Fixed(monotonic_now() + Duration::from_secs(10));
    koemawm.turn(&mut shell);
    assert_eq!(koemawm.state.launch_origin(&token), None);
    koemawm.state.clock = animation::Clock::Off;

    // the app's window, behind the one opened after it
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Launched", "Lançado");
    let launched = koemawm.state.space.elements().next().unwrap().clone();
    let _other = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Other", "Outra janela");
    assert_ne!(koemawm.state.focused_window().as_ref(), Some(&launched));

    // the app uses each token through the protocol, as GTK does with the one it was given
    let own = app.own_token(&mut koemawm, &mut shell);
    app.activate(&mut koemawm, &mut shell, &own);
    assert_ne!(
        koemawm.state.focused_window().as_ref(),
        Some(&launched),
        "a token not from the shell"
    );
    // launched again while the user is on another Área, as a single-instance app does: its
    // window comes to the user, who stays where they are
    koemawm.chord(&[56, 29, 32]); // Alt + Ctrl + D: a new Área, shown
    assert!(!koemawm.state.space.elements().any(|w| w == &launched));
    app.activate(&mut koemawm, &mut shell, &token);
    assert_eq!(koemawm.state.focused_window(), Some(launched.clone()));
    assert!(koemawm.state.space.elements().any(|w| w == &launched));
    let output = koemawm.state.space.outputs().next().unwrap().clone();
    assert_eq!(koemawm.state.workspaces[&output].visible, 1);
}

/// The shell learns each window's Área de Trabalho from the Koema
/// protocol and the visible one from `ext-workspace`, all on GTK's own connection, and a bar
/// shows only the windows of its monitor's visible Área, minimised ones included.
#[test]
fn a_bar_shows_only_the_windows_of_its_monitors_visible_area() {
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_D: u32 = 32;
    const KEY_LEFTALT: u32 = 56;
    let runtime_dir = runtime_dir("visible-area");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    koemawm.add_monitor("2", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bars", |k, s| k.bars_with_blur(s, 3));

    let _first = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Primeira");
    let first = koemawm.state.space.elements().next().unwrap().clone();
    // the monitor of the first window, and the other one, by their left edge
    let here = if koemawm.state.space.element_location(&first).unwrap().x >= size.0 {
        size.0
    } else {
        0
    };
    let there = size.0 - here;
    // a new Área on the first window's monitor, shown: the first window is now hidden
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    assert!(!koemawm.state.space.elements().any(|w| w == &first));

    let _second = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Other", "Segunda");
    let second = koemawm.state.space.elements().next().unwrap().clone();
    koemawm
        .state
        .space
        .map_element(second.clone(), (here + 100, 100), false);
    let _third = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Third", "Terceira");
    let third = koemawm
        .state
        .space
        .elements()
        .find(|w| *w != &second)
        .unwrap()
        .clone();
    koemawm
        .state
        .space
        .map_element(third.clone(), (there + 100, 100), false);

    // were the hidden first window's icon still there, it would be left of the second's, here,
    // and a click on it would activate it, which shows its Área again
    let centre = |x: i32| (f64::from(x + size.0 / 2) + ICON, f64::from(size.1 - 24));
    let here_icon = (centre(here).0 - ICON + 10.0, centre(here).1);
    let minimized = |window: &WindowElement| {
        let window = window.clone();
        move |k: &Koemawm| k.state.is_minimized(&window)
    };
    koemawm.click_until(
        &mut shell,
        here_icon,
        "the second window, alone on its Área, minimised by its icon",
        minimized(&second),
    );
    assert!(!minimized(&first)(&koemawm) && !koemawm.state.space.elements().any(|w| w == &first));
    koemawm.click_until(
        &mut shell,
        here_icon,
        "the minimised second window still on the bar, restored",
        |k| !minimized(&second)(k),
    );
    // the other monitor's bar still shows the third window alone
    koemawm.click_until(
        &mut shell,
        centre(there),
        "the third window minimised from the other bar",
        minimized(&third),
    );
}

/// With the real shell: the Menu Iniciar opens by the button of the bar
/// clicked, on its monitor, with the keyboard, and a second click closes it; typing filters the apps the system's app files
/// list, hidden ones and those not for this desktop left out; Enter opens the first one found,
/// Down chooses the next, and the Menu closes on opening an app, with Esc and with a click
/// outside; an app installed or removed meanwhile comes in or goes; the menu key opens a found
/// app's menu, which pins it.
#[test]
fn the_menu_iniciar_finds_and_opens_an_app_and_pins_one() {
    const KEY_ESC: u32 = 1;
    const KEY_ENTER: u32 = 28;
    const KEY_DOWN: u32 = 108;
    const KEY_COMPOSE: u32 = 127; // the menu key
    let runtime_dir = runtime_dir("menu-iniciar");
    pin(&runtime_dir, &[]);
    let app_files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&app_files).unwrap();
    // each app writes down the activation token it was opened with; none of this machine's
    // apps matches "qoema"
    let opened = |app: &str| runtime_dir.join(format!("opened-{app}"));
    let install = |app: &str, name: &str, more: &str| {
        let script = runtime_dir.join(format!("{app}.sh"));
        executable_file::write_executable(
            &script,
            format!(
                "#!/bin/sh\nprintf %s \"$XDG_ACTIVATION_TOKEN\" > \"{0}.new\" && mv \"{0}.new\" \"{0}\"\n",
                opened(app).display()
            ),
        );
        // GIO hands a token only to an app that declares it takes one
        let file = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}\"\nStartupNotify=true\n{more}",
            script.display()
        );
        // whole or not at all, as a package installs it: the shell may read the folder meanwhile
        let path = app_files.join(format!("org.koemaos.{app}.desktop"));
        std::fs::write(path.with_extension("new"), file).unwrap();
        std::fs::rename(path.with_extension("new"), path).unwrap();
    };
    // were the hidden ones listed, one of them would be the first found for "qoema"
    install("Alfa", "Qoema Alfa", "NoDisplay=true\n");
    install("Ambiente", "Qoema Ambiente", "OnlyShowIn=GNOME;\n");
    install("Beta", "Qoema Beta", "");
    install("Planilha", "Planilha", "Keywords=qoemática;\n");

    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    let right = (1024, 768);
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", right);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "a bar on each monitor", |k, s| k.bars_with_blur(s, 3));
    let _app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window.clone(), (100, 100), false);
    // the button is the first of the centre: alone at the centre of the right bar, and left of
    // the centre of the left one once the window's icon is there; 12 left of the centre is on
    // it either way
    let left_start = (f64::from(left.0) / 2.0 - 12.0, f64::from(left.1) - 24.0);
    let right_start = (f64::from(left.0 + right.0 / 2) - 12.0, f64::from(right.1) - 24.0);

    koemawm.press_and_release(right_start);
    let panel = koemawm.run_until(&mut shell, "the Menu with the keyboard", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(panel.monitor, 1, "on the clicked bar's monitor");
    assert_eq!(panel.layer, Layer::Top, "over the windows");
    // KoemaWM was told the button clicked
    let left_bar = Rectangle::new((0, left.1 - 48).into(), (left.0, 48).into());
    let right_bar = Rectangle::new((left.0, right.1 - 48).into(), (right.0, 48).into());
    let origin = panel.origin.expect("told");
    assert!(
        right_bar.contains_rect(origin) && origin.contains(to_point(right_start)),
        "{origin:?} is the button clicked"
    );
    let Rectangle { loc, size } = panel.geometry;
    assert_eq!(loc.y + size.h, right.1 - 48, "right above the bar");
    assert!(
        (loc.x + size.w / 2 - right.0 / 2).abs() <= 12,
        "centred on the button: {:?}",
        panel.geometry
    );
    assert_eq!(
        panel.blur,
        Some(BlurParams {
            region: Rectangle::from_size(size),
            corner_radius: 12,
            strength: 3,
        }),
        "Koema Escuro's Desfoque for .start-menu, behind its rounded corners"
    );
    assert_eq!(
        panel.glass,
        Some(builtin_glass(350)),
        "and its Vidro Líquido, with a shadow"
    );
    koemawm.press_and_release(right_start);
    koemawm.run_until(&mut shell, "a second click on the button closes it", |k, s| {
        k.no_panel(s, Some(&window))
    });
    koemawm.press_and_release(right_start);
    koemawm.run_until(&mut shell, "open again", |k, s| k.panel_with_the_keyboard(s));
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes it", |k, s| k.no_panel(s, Some(&window)));

    // the keyboard gesture of the window mode, with the pointer still on the right bar
    const ALT_S: &[u32] = &[56, 31];
    koemawm.chord(ALT_S);
    let panel = koemawm.run_until(&mut shell, "Alt + S opens the Menu", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(
        panel.monitor, 0,
        "on the active window's monitor, not the pointer's"
    );
    let origin = panel.origin.expect("told with no click");
    assert!(
        left_bar.contains_rect(origin) && origin.contains(to_point(left_start)),
        "{origin:?} is the Menu Iniciar button of that monitor's bar"
    );
    koemawm.chord(ALT_S);
    koemawm.run_until(&mut shell, "Alt + S again closes it", |k, s| {
        k.no_panel(s, Some(&window))
    });
    koemawm.press_and_release(right_start);
    koemawm.run_until(&mut shell, "the Menu open on the right", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koemawm.chord(ALT_S);
    koemawm.run_until(
        &mut shell,
        "Alt + S closes the Menu open on the other monitor",
        |k, s| k.no_panel(s, Some(&window)),
    );
    let settled = Instant::now() + ANSWER;
    while Instant::now() < settled {
        koemawm.turn(&mut shell);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        koemawm.no_panel(&shell, Some(&window)).is_some(),
        "and opens none on the window's monitor"
    );
    // no active window: on the pointer's monitor, the right one
    koemawm.press_and_release((f64::from(left.0 + 500), 300.0));
    koemawm.chord(ALT_S);
    let panel = koemawm.run_until(&mut shell, "Alt + S with no active window", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(panel.monitor, 1, "on the pointer's monitor");
    koemawm.chord(ALT_S);
    koemawm.run_until(&mut shell, "and closes it", |k, s| k.no_panel(s, None));
    koemawm.press_and_release((150.0, 150.0));
    koemawm.run_until(&mut shell, "the window active again", |k, s| {
        k.no_panel(s, Some(&window))
    });

    let open_menu = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        koemawm.press_and_release(left_start);
        let panel = koemawm.run_until(shell, "the Menu open", |k, s| k.panel_with_the_keyboard(s));
        assert_eq!(panel.monitor, 0);
        panel.geometry
    };
    open_menu(&mut koemawm, &mut shell);
    koemawm.press_and_release((150.0, 150.0));
    koemawm.run_until(
        &mut shell,
        "a click on the window closes it, and the window has the keyboard",
        |k, s| k.no_panel(s, Some(&window)),
    );

    let menu = open_menu(&mut koemawm, &mut shell);
    koemawm.type_text("qoema");
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(
        &mut shell,
        "Enter opens the first app found, which closes the Menu",
        |k, s| k.no_panel(s, Some(&window)).filter(|()| opened("Beta").exists()),
    );
    assert!(!opened("Alfa").exists() && !opened("Ambiente").exists());
    let token = std::fs::read_to_string(opened("Beta")).unwrap();
    // KoemaWM was told the app's row, kept after the Menu closed
    let origin = koemawm.state.launch_origin(&token).expect("told with the token");
    assert!(
        menu.contains_rect(origin) && origin.size.h < menu.size.h / 2,
        "{origin:?} is a row of the Menu {menu:?}"
    );
    let token = XdgActivationToken::from(token);
    assert!(
        koemawm
            .state
            .xdg_activation_state
            .data_for_token(&token)
            .is_some(),
        "opened with a token koemaWM made for the shell"
    );

    std::fs::remove_file(opened("Beta")).unwrap();
    open_menu(&mut koemawm, &mut shell);
    koemawm.type_text("qoema");
    koemawm.type_key(KEY_DOWN);
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(
        &mut shell,
        "Down chooses the second app found, by its keyword, which Enter opens",
        |k, s| {
            k.no_panel(s, Some(&window))
                .filter(|()| opened("Planilha").exists())
        },
    );
    assert!(!opened("Beta").exists());

    // the system tells the shell of app files in a while: until then Enter opens Beta, or
    // Planilha when the shell read the folder between the two changes
    install("Nova", "Qoema Nova", "");
    std::fs::remove_file(app_files.join("org.koemaos.Beta.desktop")).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let others = ["Beta", "Planilha"];
    while !opened("Nova").exists() {
        assert!(Instant::now() < deadline, "the app installed never listed");
        for app in others {
            let _ = std::fs::remove_file(opened(app));
        }
        open_menu(&mut koemawm, &mut shell);
        koemawm.type_text("qoema");
        koemawm.type_key(KEY_ENTER);
        koemawm.run_until(&mut shell, "an app opened", |k, s| {
            k.no_panel(s, Some(&window))
                .filter(|()| opened("Nova").exists() || others.iter().any(|app| opened(app).exists()))
        });
    }

    open_menu(&mut koemawm, &mut shell);
    koemawm.type_text("qoema");
    koemawm.type_key(KEY_COMPOSE);
    koemawm.run_until(&mut shell, "the first app's menu, with the keyboard", |k, s| {
        let menu = matches!(
            k.state.seat.get_keyboard().unwrap().current_focus(),
            Some(KeyboardFocusTarget::Surface(_))
        );
        let panels = k.panels(s);
        (menu && panels.len() == 1 && !panels[0].keyboard).then_some(())
    });
    // its one item has the keyboard
    koemawm.type_key(KEY_ENTER);
    let config = runtime_dir.join("config/koema");
    koemawm.run_until(&mut shell, "its item pins it", |_, _| {
        pinned::read(&config)
            .unwrap()
            .filter(|apps| apps == &["org.koemaos.Nova.desktop"])
    });
}

/// The menu of an app's icon on the bar, opened by a right click, takes
/// the keyboard from the window while it is open: the arrows and Enter choose, Esc closes, and the
/// window gets the keyboard back; a click outside closes only the menu.
#[test]
fn an_apps_icon_menu_works_from_the_keyboard_and_gives_it_back_to_the_window() {
    const KEY_ESC: u32 = 1;
    const KEY_ENTER: u32 = 28;
    const KEY_UP: u32 = 103;
    const KEY_DOWN: u32 = 108;
    const KEY_A: u32 = 30;
    let runtime_dir = runtime_dir("menu-da-barra");
    pin(&runtime_dir, &[]);
    // an app file for the window, so that its menu offers to pin it; a new window of it, were
    // that item chosen, writes down that it was opened
    let opened = runtime_dir.join("opened");
    let script = runtime_dir.join("app.sh");
    executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", opened.display()));
    let app_files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&app_files).unwrap();
    std::fs::write(
        app_files.join("org.koemaos.TestApp.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Teste\nExec=\"{}\"\n",
            script.display()
        ),
    )
    .unwrap();

    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    // the desktop clicked below is the shell's own wallpaper
    koemawm.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[size]));
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window.clone(), (100, 100), false);
    assert!(app.sync(&mut koemawm, &mut shell).keyboard);
    let icon = (f64::from(size.0) / 2.0 + ICON, f64::from(size.1 - 24));

    let menu_open = |k: &Koemawm, s: &ShellSupervisor| {
        let keyboard = k.state.seat.get_keyboard().unwrap().current_focus();
        let menu = matches!(keyboard, Some(KeyboardFocusTarget::Surface(_)));
        (menu && k.bar_menus(s) == 1 && k.panels(s).is_empty()).then_some(())
    };
    let window_back = |k: &Koemawm, s: &ShellSupervisor| {
        (k.bar_menus(s) == 0 && k.state.focused_window().as_ref() == Some(&window)).then_some(())
    };
    // a right click before the shell laid the icon out does nothing: until the menu opens
    let open_menu = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            koemawm.press_and_release_button(icon, BTN_RIGHT);
            let answer = Instant::now() + ANSWER;
            while Instant::now() < answer {
                koemawm.turn(shell);
                if menu_open(koemawm, shell).is_some() {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            assert!(Instant::now() < deadline, "the icon's menu never opened");
        }
    };

    open_menu(&mut koemawm, &mut shell);
    assert!(
        !app.sync(&mut koemawm, &mut shell).keyboard,
        "the menu has the keyboard"
    );
    // from "Nova janela", the first, to the last, "Fechar todas as janelas", and back to the
    // second, "Fixar na Barra de Tarefas"
    for key in [KEY_DOWN, KEY_DOWN, KEY_UP, KEY_ENTER] {
        koemawm.type_key(key);
    }
    let config = runtime_dir.join("config/koema");
    koemawm.run_until(&mut shell, "Down, Up and Enter pin the app", |_, _| {
        pinned::read(&config)
            .unwrap()
            .filter(|apps| apps == &["org.koemaos.TestApp.desktop"])
    });
    assert!(!opened.exists(), "no new window opened");
    koemawm.run_until(
        &mut shell,
        "the menu closed, the window has the keyboard",
        window_back,
    );
    let events = app.sync(&mut koemawm, &mut shell);
    assert!(events.keyboard);
    assert!(
        events.keys.is_empty(),
        "no key reached the window while the menu was open"
    );
    koemawm.type_key(KEY_A);
    assert_eq!(app.sync(&mut koemawm, &mut shell).keys, [KEY_A]);

    open_menu(&mut koemawm, &mut shell);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes the menu", window_back);
    assert_eq!(
        pinned::read(&config).unwrap().unwrap(),
        ["org.koemaos.TestApp.desktop"],
        "Esc chose nothing"
    );

    // a click right after lands where it is: on the clock, which opens the calendar
    koemawm.press_and_release((f64::from(size.0) - 30.0, f64::from(size.1 - 24)));
    koemawm.run_until(&mut shell, "the calendar open", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    // the right click closes it, as any press elsewhere on the bar does, and the menu takes
    // the keyboard, which Esc gives back to the window
    open_menu(&mut koemawm, &mut shell);
    assert!(koemawm.panels(&shell).is_empty());
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes the menu", window_back);

    open_menu(&mut koemawm, &mut shell);
    koemawm.press_and_release((900.0, 300.0)); // on the desktop
    koemawm.run_until(
        &mut shell,
        "a click outside closes only the menu: the window keeps the keyboard",
        window_back,
    );
    assert!(!koemawm.state.is_minimized(&window));
    let events = app.sync(&mut koemawm, &mut shell);
    assert!(events.keyboard);
    assert_eq!(events.keys, [KEY_A]);
}

/// The bar follows the pinned file when it is saved, by the Painel de
/// Configurações or by hand: an app taken out and another put in its place.
#[test]
fn the_bar_follows_the_pinned_file_when_it_is_saved() {
    let runtime_dir = runtime_dir("fixados-no-arquivo");
    let app_files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&app_files).unwrap();
    // each app writes down that it was opened
    for app in ["Antes", "Depois"] {
        let script = runtime_dir.join(format!("{app}.sh"));
        let opened = runtime_dir.join(app);
        executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", opened.display()));
        std::fs::write(
            app_files.join(format!("org.koemaos.{app}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={app}\nExec=\"{}\"\n",
                script.display()
            ),
        )
        .unwrap();
    }
    pin(&runtime_dir, &["org.koemaos.Antes.desktop"]);

    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    pin(&runtime_dir, &["org.koemaos.Depois.desktop"]);
    // until the bar follows, the click lands on the app pinned before
    let icon = (f64::from(size.0) / 2.0 + ICON, f64::from(size.1 - 24));
    koemawm.click_until(&mut shell, icon, "the app now pinned opened", |_| {
        runtime_dir.join("Depois").exists()
    });
}

/// With the real shell: once its bar is laid out, the shell tells koemaWM
/// where each window's button is (`set_rectangle` of the window list), relative to the bar,
/// which koemaWM reads in screen coordinates. Windows grouped under one button get its
/// rectangle; an icon coming in or going moves the others, which are told again; a window on
/// the other monitor gets the button of that monitor's bar.
#[test]
fn the_shell_tells_koemawm_where_each_windows_icon_is_on_its_monitors_bar() {
    let runtime_dir = runtime_dir("icon-rectangles");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    koemawm.add_monitor("2", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bars", |k, s| k.bars_with_blur(s, 3));
    let target = |window: &WindowElement| {
        let window = window.clone();
        move |k: &Koemawm, _: &ShellSupervisor| k.state.minimize_target(&window)
    };

    let _first = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Primeira");
    let first = koemawm.state.space.elements().next().unwrap().clone();
    // the monitor of the first window, by its left edge, and the other one
    let here = koemawm.state.space.element_location(&first).unwrap().x / size.0 * size.0;
    let there = size.0 - here;
    let bar = koemawm.bars(&shell)[(here / size.0) as usize]
        .as_ref()
        .unwrap()
        .geometry;
    let bar = Rectangle::new((here + bar.loc.x, bar.loc.y).into(), bar.size);
    // the shell tells after each frame it draws: the first one, with the button still being
    // laid out, can carry a sliver above the bar, told again once the button has its place
    let alone = koemawm.run_until(&mut shell, "the first window's icon on its bar", |k, s| {
        target(&first)(k, s).filter(|told| bar.contains_rect(*told))
    });
    // where the other tests click it
    let click = (here + size.0 / 2 + ICON as i32, size.1 - 24);
    assert!(alone.contains(click), "{alone:?} holds {click:?}");

    // another app's window comes in on the same monitor: the first's icon moves left
    let _second = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Other", "Segunda");
    let second = koemawm
        .state
        .space
        .elements()
        .find(|w| **w != first)
        .unwrap()
        .clone();
    koemawm
        .state
        .space
        .map_element(second.clone(), (here + 100, 100), false);
    let moved = koemawm.run_until(&mut shell, "the first window's icon told again", |k, s| {
        target(&first)(k, s).filter(|r| r.loc.x < alone.loc.x)
    });
    let next = koemawm.run_until(&mut shell, "the second window's icon", |k, s| {
        target(&second)(k, s).filter(|r| r.loc.x > moved.loc.x)
    });
    assert_eq!((next.loc.y, next.size), (moved.loc.y, moved.size));

    // a window of the first app: grouped under its button
    let _third = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Terceira");
    let third = koemawm
        .state
        .space
        .elements()
        .find(|w| **w != first && **w != second);
    let third = third.unwrap().clone();
    koemawm
        .state
        .space
        .map_element(third.clone(), (here + 200, 100), false);
    koemawm.run_until(&mut shell, "the grouped window's icon", |k, s| {
        target(&third)(k, s).filter(|r| Some(*r) == target(&first)(k, s))
    });

    // the second goes: the first's button goes back where it was alone
    drop(_second);
    koemawm.run_until(&mut shell, "the first window's icon back", |k, s| {
        target(&first)(k, s).filter(|r| *r == alone)
    });

    // on the other monitor, the button of that monitor's bar
    koemawm
        .state
        .space
        .map_element(first.clone(), (there + 100, 100), false);
    // the other bar's button may be told once before it is laid out, a sliver above the bar,
    // as the first one: only a rectangle on the bar is the icon
    let other_bar = koemawm.bars(&shell)[(there / size.0) as usize]
        .as_ref()
        .unwrap()
        .geometry;
    let other_bar = Rectangle::new((there + other_bar.loc.x, other_bar.loc.y).into(), other_bar.size);
    let other = koemawm.run_until(&mut shell, "the icon on the other bar", |k, s| {
        target(&first)(k, s).filter(|r| other_bar.contains_rect(*r))
    });
    assert!(
        other.contains((there + size.0 / 2 + ICON as i32, size.1 - 24)),
        "{other:?}"
    );
}

/// How far right of a bar's centre its one app icon is: the Menu Iniciar button and the icon,
/// each 44 wide in Koema Escuro, are centred together.
const ICON: f64 = 22.0;

/// How long the shell has to answer a click.
const ANSWER: Duration = Duration::from_secs(2);

impl Koemawm {
    /// Clicks at `at` until `done`: a click that lands before the shell has laid the icon out
    /// does nothing, so it is repeated, each time after giving the shell [`ANSWER`].
    fn click_until(
        &mut self,
        shell: &mut ShellSupervisor,
        at: (f64, f64),
        what: &str,
        done: impl Fn(&Self) -> bool,
    ) {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            self.press_and_release(at);
            let answer = Instant::now() + ANSWER;
            while Instant::now() < answer {
                self.turn(shell);
                if done(self) {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        panic!("{what}: not within {TIMEOUT:?}; shell {:?}", shell.status());
    }

    /// One click at `at`, then [`ANSWER`] of koemaWM's loop, for a click that changes nothing.
    fn click(&mut self, shell: &mut ShellSupervisor, at: (f64, f64)) {
        self.press_and_release(at);
        let answer = Instant::now() + ANSWER;
        while Instant::now() < answer {
            self.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn press_and_release(&mut self, at: (f64, f64)) {
        self.press_and_release_button(at, BTN_LEFT);
    }

    fn press_and_release_button(&mut self, at: (f64, f64), button: u32) {
        let time = self.time();
        self.state.pointer_motion(at.into(), time);
        self.state.pointer_button(button, ButtonState::Pressed, time);
        self.state.pointer_button(button, ButtonState::Released, time);
    }

    /// Where the popups the shell has open on its bars are, on their monitor.
    fn bar_popups(&self, shell: &ShellSupervisor) -> Vec<Rectangle<i32, Logical>> {
        let client = shell.client().map(|c| c.id());
        let mut found = Vec::new();
        for output in &self.outputs {
            let map = layer_map_for_output(output);
            for layer in map.layers().filter(|l| {
                l.namespace() == "koema-taskbar" && l.wl_surface().client().map(|c| c.id()) == client
            }) {
                let at = map.layer_geometry(layer).unwrap_or_default().loc;
                for (popup, place) in PopupManager::popups_for_surface(layer.wl_surface()) {
                    found.push(Rectangle::new(at + place, popup.geometry().size));
                }
            }
        }
        found
    }

    /// The monitor whose bar of the shell has the keyboard itself, not a menu of it.
    fn taskbar_with_the_keyboard(&self, shell: &ShellSupervisor) -> Option<usize> {
        let client = shell.client().map(|c| c.id());
        let keyboard = self.state.seat.get_keyboard().unwrap().current_focus();
        let Some(KeyboardFocusTarget::Surface(focus)) = keyboard else {
            return None;
        };
        self.outputs.iter().position(|output| {
            layer_map_for_output(output).layers().any(|l| {
                l.namespace() == "koema-taskbar"
                    && l.wl_surface().client().map(|c| c.id()) == client
                    && l.wl_surface() == &focus
            })
        })
    }

    /// How many menus the shell has open on its bars.
    fn bar_menus(&self, shell: &ShellSupervisor) -> usize {
        let client = shell.client().map(|c| c.id());
        let on = |output| {
            let map = layer_map_for_output(output);
            map.layers()
                .filter(|l| {
                    l.namespace() == "koema-taskbar" && l.wl_surface().client().map(|c| c.id()) == client
                })
                .map(|l| PopupManager::popups_for_surface(l.wl_surface()).count())
                .sum::<usize>()
        };
        self.outputs.iter().map(on).sum()
    }
}

/// An app's window on its own connection to koemaWM, as the window list sees it.
struct TestWindow {
    conn: Connection,
    queue: EventQueue<WindowEvents>,
    events: WindowEvents,
    activation: xdg_activation_v1::XdgActivationV1,
    surface: wl_surface::WlSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    shm: wl_shm::WlShm,
    registry: wl_registry::WlRegistry,
}

#[derive(Default)]
struct WindowEvents {
    globals: Vec<(u32, String, u32)>,
    configure: Option<u32>,
    synced: bool,
    /// The activation token koemaWM made for the app.
    token: Option<String>,
    /// Whether the window has the keyboard.
    keyboard: bool,
    /// The evdev codes of the keys pressed in the window.
    keys: Vec<u32>,
    /// koemaWM asked the window to close.
    asked_to_close: bool,
}

impl TestWindow {
    /// Maps a 200 x 150 window with `app_id` and `title`.
    fn open(koemawm: &mut Koemawm, shell: &mut ShellSupervisor, app_id: &str, title: &str) -> Self {
        Self::open_sized(koemawm, shell, app_id, title, (200, 150))
    }

    /// Maps a window of `size` with `app_id` and `title`.
    fn open_sized(
        koemawm: &mut Koemawm,
        shell: &mut ShellSupervisor,
        app_id: &str,
        title: &str,
        size: (i32, i32),
    ) -> Self {
        let (server_end, client_end) = UnixStream::pair().unwrap();
        // marked as the lock screen koemaWM started: `lock_session` of these windows plays it
        let data = Arc::new(ClientState {
            is_locker: true,
            ..ClientState::default()
        });
        koemawm.display.handle().insert_client(server_end, data).unwrap();
        let conn = Connection::from_socket(client_end).unwrap();
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let mut events = WindowEvents::default();
        roundtrip(&conn, &mut queue, &mut events, koemawm, shell);

        let global = |interface: &str| {
            let (name, _, version) = events.globals.iter().find(|g| g.1 == interface).unwrap();
            (*name, *version)
        };
        let (name, version) = global("wl_compositor");
        let compositor: wl_compositor::WlCompositor = registry.bind(name, version.min(6), &qh, ());
        let wm_base: xdg_wm_base::XdgWmBase = registry.bind(global("xdg_wm_base").0, 1, &qh, ());
        let shm: wl_shm::WlShm = registry.bind(global("wl_shm").0, 1, &qh, ());
        let activation = registry.bind(global("xdg_activation_v1").0, 1, &qh, ());
        let seat: wl_seat::WlSeat = registry.bind(global("wl_seat").0, 1, &qh, ());
        seat.get_keyboard(&qh, ());

        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id(app_id.into());
        toplevel.set_title(title.into());
        surface.commit();
        roundtrip(&conn, &mut queue, &mut events, koemawm, shell);

        xdg_surface.ack_configure(events.configure.expect("a configure"));
        let (width, height) = size;
        let file = unlinked_file();
        // opaque steel blue (B, G, R, A in memory), so the picture tests show the window
        let pixels = [0xc0, 0x90, 0x60, 0xff].repeat((width * height) as usize);
        std::io::Write::write_all(&mut &file, &pixels).unwrap();
        let pool = shm.create_pool(file.as_fd(), width * height * 4, &qh, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, wl_shm::Format::Argb8888, &qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        roundtrip(&conn, &mut queue, &mut events, koemawm, shell);
        Self {
            conn,
            queue,
            events,
            activation,
            surface,
            toplevel,
            shm,
            registry,
        }
    }

    /// Asks koemaWM to lock the session, as a lock screen does: from then on nothing of the
    /// session is shown.
    fn lock_session(&mut self, koemawm: &mut Koemawm, shell: &mut ShellSupervisor) {
        let global = self
            .events
            .globals
            .iter()
            .find(|g| g.1 == "ext_session_lock_manager_v1");
        let name = global.expect("koemaWM offers the session lock").0;
        let qh = self.queue.handle();
        let manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 =
            self.registry.bind(name, 1, &qh, ());
        manager.lock(&qh, ());
        roundtrip(&self.conn, &mut self.queue, &mut self.events, koemawm, shell);
    }

    /// Paints the window, 200 x 150, in `colour`: [B, G, R, A].
    fn paint(&mut self, koemawm: &mut Koemawm, shell: &mut ShellSupervisor, colour: [u8; 4]) {
        use std::io::Write;
        let (width, height) = (200, 150);
        let mut file = unlinked_file();
        file.write_all(&colour.repeat((width * height) as usize)).unwrap();
        let qh = self.queue.handle();
        let pool = self.shm.create_pool(file.as_fd(), width * height * 4, &qh, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, wl_shm::Format::Argb8888, &qh, ());
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, width, height);
        self.surface.commit();
        roundtrip(&self.conn, &mut self.queue, &mut self.events, koemawm, shell);
    }

    /// A token the app asks koemaWM for itself, with no input of its own.
    fn own_token(&mut self, koemawm: &mut Koemawm, shell: &mut ShellSupervisor) -> String {
        let token = self.activation.get_activation_token(&self.queue.handle(), ());
        token.set_surface(&self.surface);
        token.commit();
        roundtrip(&self.conn, &mut self.queue, &mut self.events, koemawm, shell);
        self.events.token.take().expect("koemaWM made a token")
    }

    /// The app asks, through xdg-activation, for its window to be brought to the user.
    fn activate(&mut self, koemawm: &mut Koemawm, shell: &mut ShellSupervisor, token: &str) {
        self.activation.activate(token.into(), &self.surface);
        roundtrip(&self.conn, &mut self.queue, &mut self.events, koemawm, shell);
    }

    /// What koemaWM sent the app until now.
    fn sync(&mut self, koemawm: &mut Koemawm, shell: &mut ShellSupervisor) -> &WindowEvents {
        roundtrip(&self.conn, &mut self.queue, &mut self.events, koemawm, shell);
        &self.events
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WindowEvents {
    fn event(
        events: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { .. } => events.keyboard = true,
            wl_keyboard::Event::Leave { .. } => events.keyboard = false,
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => events.keys.push(key),
            _ => {}
        }
    }
}
delegate_noop!(WindowEvents: ignore wl_seat::WlSeat);

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for WindowEvents {
    fn event(
        events: &mut Self,
        _: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            events.token = Some(token);
        }
    }
}

delegate_noop!(WindowEvents: ignore xdg_activation_v1::XdgActivationV1);

/// A file for a buffer's pixels, gone from the file system once open.
fn unlinked_file() -> std::fs::File {
    // one name per test thread: the tests that open windows run at the same time
    let name = format!("buffer-{}-{:?}", std::process::id(), thread::current().id());
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    file
}

/// wl_display.sync, turning koemaWM until the client has the answer.
fn roundtrip(
    conn: &Connection,
    queue: &mut EventQueue<WindowEvents>,
    events: &mut WindowEvents,
    koemawm: &mut Koemawm,
    shell: &mut ShellSupervisor,
) {
    events.synced = false;
    conn.display().sync(&queue.handle(), ());
    for _ in 0..100 {
        conn.flush().unwrap();
        koemawm.turn(shell);
        if let Some(guard) = queue.prepare_read() {
            // the socket is read with MSG_DONTWAIT: nothing yet is not an error
            let _ = guard.read();
        }
        queue.dispatch_pending(events).unwrap();
        if events.synced {
            return;
        }
    }
    panic!("roundtrip did not complete");
}

impl Dispatch<wl_registry::WlRegistry, ()> for WindowEvents {
    fn event(
        events: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            events.globals.push((name, interface, version));
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for WindowEvents {
    fn event(
        events: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        events.synced = true;
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for WindowEvents {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for WindowEvents {
    fn event(
        events: &mut Self,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            events.configure = Some(serial);
        }
    }
}

delegate_noop!(WindowEvents: ignore wl_compositor::WlCompositor);
delegate_noop!(WindowEvents: ignore ext_session_lock_manager_v1::ExtSessionLockManagerV1);
delegate_noop!(WindowEvents: ignore ext_session_lock_v1::ExtSessionLockV1);
delegate_noop!(WindowEvents: ignore wl_surface::WlSurface);
delegate_noop!(WindowEvents: ignore wl_shm::WlShm);
delegate_noop!(WindowEvents: ignore wl_shm_pool::WlShmPool);
delegate_noop!(WindowEvents: ignore wl_buffer::WlBuffer);
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for WindowEvents {
    fn event(
        events: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            events.asked_to_close = true;
        }
    }
}

/// The faixa de erros' namespace.
const ERROR_STRIP: &str = "koema-config-errors";

impl Koemawm {
    /// The faixa de erros of the shell running now on each monitor, once every monitor has one
    /// laid out.
    fn error_strips(&self, shell: &ShellSupervisor) -> Option<Vec<ErrorStrip>> {
        let client = shell.client()?.id();
        self.outputs
            .iter()
            .map(|output| {
                let map = layer_map_for_output(output);
                let layer = map.layers().find(|layer| {
                    layer.namespace() == ERROR_STRIP
                        && layer.wl_surface().client().map(|c| c.id()) == Some(client.clone())
                })?;
                Some(ErrorStrip {
                    // the first commit, before koemaWM's size, has none
                    geometry: map.layer_geometry(layer).filter(|g| !g.size.is_empty())?,
                    layer: layer.layer(),
                    keyboard: layer.cached_state().keyboard_interactivity,
                    blur: surface_blur(layer.wl_surface()),
                })
            })
            .collect()
    }

    /// No faixa de erros on any monitor.
    fn no_error_strip(&self) -> bool {
        self.layers()
            .iter()
            .flatten()
            .all(|namespace| namespace != ERROR_STRIP)
    }

    /// koemaWM's loop for [`ANSWER`], for what must not change.
    fn idle(&mut self, shell: &mut ShellSupervisor) {
        let answer = Instant::now() + ANSWER;
        while Instant::now() < answer {
            self.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[derive(Debug, PartialEq)]
struct ErrorStrip {
    /// On its monitor.
    geometry: Rectangle<i32, Logical>,
    layer: Layer,
    keyboard: KeyboardInteractivity,
    blur: Option<BlurParams>,
}

/// Errors of koemaWM's files, told through the Protocolo Koema, and of the
/// shell's own files show in a strip above the bar of each monitor, one per line, each with a
/// button that opens its file in the default text editor. The strip goes when the errors are
/// fixed, can be dismissed, comes back when an error changes and after a restart, and leaves an
/// open Painel and the keyboard alone.
#[test]
fn the_faixa_de_erros_shows_the_errors_of_koemawm_and_of_the_shell_until_they_are_fixed() {
    let runtime_dir = runtime_dir("faixa-de-erros");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    // the default text editor writes down the file it was asked to open
    let opened = runtime_dir.join("opened");
    let script = runtime_dir.join("editor.sh");
    executable_file::write_executable(
        &script,
        format!(
            "#!/bin/sh\nprintf %s \"$1\" > \"{0}.new\" && mv \"{0}.new\" \"{0}\"\n",
            opened.display()
        ),
    );
    let app_files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&app_files).unwrap();
    std::fs::write(
        app_files.join("org.koemaos.Editor.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Editor\nExec=\"{}\" %f\nMimeType=text/plain;\n",
            script.display()
        ),
    )
    .unwrap();
    std::fs::write(
        runtime_dir.join("config/mimeapps.list"),
        "[Default Applications]\ntext/plain=org.koemaos.Editor.desktop\n",
    )
    .unwrap();

    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    let right = (1024, 768);
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", right);
    koemawm.state.load_config(&config);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "a bar on each monitor", |k, s| k.bars_with_blur(s, 3));
    koemawm.idle(&mut shell);
    assert!(koemawm.no_error_strip(), "no error, no strip");

    // an error of koemaWM's file, which koemaWM tells
    std::fs::write(config.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 0\n").unwrap();
    koemawm.state.load_config(&config);
    let strips = koemawm.run_until(
        &mut shell,
        "a strip on each monitor, with its Desfoque",
        |k, s| {
            k.error_strips(s)
                .filter(|strips| strips.iter().all(|strip| strip.blur.is_some()))
        },
    );
    for (strip, size) in strips.iter().zip([left, right]) {
        let Rectangle {
            loc,
            size: strip_size,
        } = strip.geometry;
        assert_eq!(
            (loc.x, strip_size.w, loc.y + strip_size.h),
            (0, size.0, size.1 - 48),
            "the whole width of its monitor, right above the bar"
        );
        assert_eq!(strip.layer, Layer::Top, "behind a fullscreen window, as the bar");
        assert_eq!(
            strip.keyboard,
            KeyboardInteractivity::None,
            "never with the keyboard"
        );
        assert_eq!(
            strip.blur,
            Some(BlurParams {
                region: Rectangle::from_size(strip_size),
                corner_radius: 0,
                strength: 3,
            }),
            "the Desfoque Koema Escuro declares for .config-errors"
        );
    }
    let one_line = strips[0].geometry.size.h;
    let first_monitor = koemawm.outputs[0].clone();
    assert_eq!(
        koemawm.state.usable_area(&first_monitor).size.h,
        left.1 - 48 - one_line,
        "windows are not covered by it"
    );

    // the line's button, at its left end, opens the file in the default text editor
    let strip_middle = f64::from(left.1 - 48 - one_line / 2);
    koemawm.click_until(&mut shell, (24.0, strip_middle), "the editor opened", |_| {
        opened.exists()
    });
    assert_eq!(
        std::fs::read_to_string(&opened).unwrap(),
        config.join("koemawm.toml").display().to_string()
    );

    // and an error of the shell's own: the Tema it chooses
    std::fs::write(themes.join("broken.css"), ".taskbar { colr: red; }\n").unwrap();
    std::fs::write(config.join("shell.toml"), "theme = \"broken.css\"\n").unwrap();
    let two_lines = koemawm.run_until(&mut shell, "a second line", |k, s| {
        k.error_strips(s)
            .map(|strips| strips[0].geometry.size.h)
            .filter(|&h| h > one_line)
    });

    // koemaWM's fixed: the Tema's line is left
    std::fs::write(config.join("koemawm.toml"), "").unwrap();
    koemawm.state.load_config(&config);
    koemawm.run_until(&mut shell, "one line left", |k, s| {
        k.error_strips(s)
            .filter(|strips| strips[0].geometry.size.h == one_line)
    });

    // a Painel opened over it, which a click on the strip leaves open with the keyboard
    let clock = (f64::from(left.0) - 30.0, f64::from(left.1) - 24.0);
    koemawm.press_and_release(clock);
    let panel = koemawm.run_until(&mut shell, "the calendar", |k, s| k.panel_with_the_keyboard(s));
    let Rectangle { loc, size } = panel.geometry;
    assert_eq!(loc.y + size.h, left.1 - 48 - one_line, "right above the strip");
    // dismissed by its button at its right end
    let dismiss = (f64::from(left.0) - 24.0, strip_middle);
    koemawm.click_until(&mut shell, dismiss, "the strip dismissed", |k| k.no_error_strip());
    assert!(
        koemawm.panel_with_the_keyboard(&shell).is_some(),
        "the Painel is still open, with the keyboard"
    );
    koemawm.type_key(1); // Esc
    koemawm.run_until(&mut shell, "the calendar closed", |k, s| k.no_panel(s, None));

    // the same error read again does not bring it back; another one does
    std::fs::write(config.join("shell.toml"), "theme = \"broken.css\"\n").unwrap();
    koemawm.idle(&mut shell);
    assert!(koemawm.no_error_strip(), "the same error, still dismissed");
    std::fs::write(themes.join("broken.css"), ".taskbar { colour: red; }\n").unwrap();
    koemawm.run_until(&mut shell, "the strip back for the error changed", |k, s| {
        k.error_strips(s)
    });

    // a restarted shell shows the errors in force, its own and koemaWM's
    std::fs::write(config.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 0\n").unwrap();
    koemawm.state.load_config(&config);
    koemawm.run_until(&mut shell, "two lines", |k, s| {
        k.error_strips(s)
            .filter(|strips| strips[0].geometry.size.h == two_lines)
    });
    let first = shell.pid().unwrap();
    // by its pid, never by name: an unrelated `koema-shell` may be running on this machine
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();
    let strips = koemawm.run_until(&mut shell, "the restarted shell's two lines", |k, s| {
        s.pid().filter(|&pid| pid != first)?;
        k.error_strips(s)
            .filter(|strips| strips.iter().all(|strip| strip.geometry.size.h == two_lines))
    });
    for (strip, size) in strips.iter().zip([left, right]) {
        let Rectangle {
            loc,
            size: strip_size,
        } = strip.geometry;
        assert_eq!(
            loc.y + strip_size.h,
            size.1 - 48,
            "made right after the bar, and still above it"
        );
    }
    assert_eq!(
        koemawm.bars(&shell),
        [Some(builtin_bar(left)), Some(builtin_bar(right))]
    );

    // every error fixed: it goes away by itself
    std::fs::write(config.join("koemawm.toml"), "").unwrap();
    koemawm.state.load_config(&config);
    std::fs::write(config.join("shell.toml"), "").unwrap();
    koemawm.run_until(&mut shell, "no strip", |k, _| k.no_error_strip().then_some(()));
    assert_eq!(
        koemawm.state.usable_area(&first_monitor).size.h,
        left.1 - 48,
        "its room given back to the windows"
    );
}

/// The Ilha's namespace.
const ISLAND: &str = "koema-island";

/// Where a bar of the Ilha is, if laid out, and its Desfoque.
type IslandLayout = (Option<Rectangle<i32, Logical>>, Option<BlurParams>);

/// A bar of the Ilha, as koemaWM has it.
#[derive(Debug)]
struct IslandBar {
    /// On its monitor.
    geometry: Rectangle<i32, Logical>,
    layer: Layer,
    keyboard: KeyboardInteractivity,
    blur: Option<BlurParams>,
    surface: smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
}

impl Koemawm {
    /// Each monitor's bars of the Ilha, as they are laid out and blurred, for a failed wait.
    fn island_layout(&self) -> Vec<Vec<IslandLayout>> {
        let on = |output| {
            let map = layer_map_for_output(output);
            (map.layers().filter(|layer| layer.namespace() == ISLAND))
                .map(|layer| (map.layer_geometry(layer), surface_blur(layer.wl_surface())))
                .collect()
        };
        self.outputs.iter().map(on).collect()
    }

    /// The bars of the Ilha of the shell running now on each monitor, top to bottom, once every
    /// monitor has `count` laid out.
    fn islands(&self, shell: &ShellSupervisor, count: usize) -> Option<Vec<Vec<IslandBar>>> {
        self.islands_each(shell, &vec![count; self.outputs.len()])
    }

    /// As [`islands`](Self::islands), once each monitor, left to right, has its count laid out.
    fn islands_each(&self, shell: &ShellSupervisor, counts: &[usize]) -> Option<Vec<Vec<IslandBar>>> {
        let client = shell.client()?.id();
        (self.outputs.len() == counts.len()).then_some(())?;
        (self.outputs.iter().zip(counts))
            .map(|(output, &count)| {
                let map = layer_map_for_output(output);
                let mine = map.layers().filter(|layer| {
                    layer.namespace() == ISLAND
                        && layer.wl_surface().client().map(|c| c.id()) == Some(client.clone())
                });
                let mut bars = mine
                    .map(|layer| {
                        Some(IslandBar {
                            geometry: map.layer_geometry(layer).filter(|g| !g.size.is_empty())?,
                            layer: layer.layer(),
                            keyboard: layer.cached_state().keyboard_interactivity,
                            blur: surface_blur(layer.wl_surface()),
                            surface: layer.wl_surface().clone(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                bars.sort_by_key(|bar| bar.geometry.loc.y);
                (bars.len() == count).then_some(bars)
            })
            .collect()
    }
}

/// Whether each bar's Desfoque covers the whole bar: what a Tema with a Desfoque for `.island`
/// gives every bar that shows something.
fn blurred_over_the_whole(bars: &[Vec<IslandBar>]) -> bool {
    bars.iter().flatten().all(|bar| {
        bar.blur
            .is_some_and(|blur| blur.region == Rectangle::from_size(bar.geometry.size))
    })
}

/// What the Ilha's bar named `name` on `monitor` shows, as the screen reader has it.
fn island_window(screen: &seen::Screen, name: &str, monitor: &str) -> seen::Screen {
    screen.window(&format!("Barra “{name}” da Ilha do monitor {monitor}"))
}

/// The Ilha, a bar of it on each monitor floating 8 px below the top edge,
/// centred and as wide as its clock, with Koema Escuro's Desfoque behind its rounded corners. It
/// reserves its room and never takes the keyboard; it changes with `island.toml` when that is
/// saved, keeps itself through an error in it, follows the Tema, comes and goes with its monitor
/// and comes back after a restart. Its clock is read through the accessibility tree.
#[test]
fn the_ilha_floats_at_the_top_of_each_monitor_and_follows_its_file() {
    let runtime_dir = runtime_dir("ilha");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("shell.toml"), "clock = \"24h\"\n").unwrap();
    let one_clock = "[[bar]]\nname = \"main\"\nright = [\"clock\"]\n";
    island(&runtime_dir, one_clock);
    let seen = Seen::start("shell-ilha");
    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    let middle = (1920, 1080);
    let first = koemawm.add_monitor("1", left);
    let second = koemawm.add_monitor("2", middle);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));

    let islands = koemawm.run_until(&mut shell, "a bar of the Ilha on each monitor", |k, s| {
        k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars))
    });
    let height = islands[0][0].geometry.size.h;
    assert_eq!(height, 40, "Koema Escuro's height for .island");
    for (bars, size) in islands.iter().zip([left, middle]) {
        let bar = &bars[0];
        let Rectangle { loc, size: bar_size } = bar.geometry;
        assert_eq!(
            (loc.x, loc.y),
            (size.0 / 2 - bar_size.w / 2, 8),
            "centred, 8 px below the top edge"
        );
        assert!(bar_size.w < 200, "as wide as its clock: {bar_size:?}");
        assert_eq!(bar.layer, Layer::Top, "behind a fullscreen window, as the bar");
        assert_eq!(
            bar.keyboard,
            KeyboardInteractivity::None,
            "never with the keyboard"
        );
        assert_eq!(
            bar.blur,
            Some(BlurParams {
                region: Rectangle::from_size(bar_size),
                corner_radius: 12,
                strength: 3,
            }),
            "Koema Escuro's Desfoque for .island, behind its rounded corners"
        );
        assert_eq!(
            surface_glass(&bar.surface),
            Some(builtin_glass(350)),
            "and its Vidro Líquido, with a shadow"
        );
    }
    let one = islands[0][0].geometry.size.w;
    assert_eq!(
        koemawm.state.usable_area(&second),
        Rectangle::new((1280, 8 + 40).into(), (1920, 1080 - 48 - 48).into()),
        "its room, the gap counted, taken from the windows' area of its own monitor"
    );
    assert_eq!(
        koemawm.shell_layer_surfaces(&shell),
        6,
        "a bar, a wallpaper and the Ilha per monitor"
    );

    // shell.toml's format, on the clock of each monitor's Ilha
    let time = || koema_shell::clock::text(&glib::DateTime::now_local().unwrap(), Clock::Hours24);
    for monitor in ["headless-1", "headless-2"] {
        let what = format!("the time on the clock of {monitor}'s Ilha");
        koemawm.run_until(&mut shell, &what, |_, _| {
            let before = time();
            let bar = island_window(&seen.screen(), "main", monitor);
            let after = time();
            (bar.says(&before) || bar.says(&after)).then_some(())
        });
    }

    // a maximised window starts below it, and a click on it leaves the keyboard with the window
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window.clone(), (100, 100), false);
    app.toplevel.set_maximized();
    app.sync(&mut koemawm, &mut shell);
    let area = koemawm.state.usable_area(&first);
    assert_eq!(area.loc, (0, 8 + 40).into());
    assert_eq!(
        koemawm.state.space.element_location(&window),
        Some(area.loc),
        "the maximised window starts below the Ilha and its gap"
    );
    let with_the_window = Some(KeyboardFocusTarget::Window(window.clone()));
    assert_eq!(
        koemawm.state.seat.get_keyboard().unwrap().current_focus(),
        with_the_window
    );
    koemawm.click(&mut shell, (f64::from(left.0) / 2.0, 28.0));
    assert_eq!(
        koemawm.state.seat.get_keyboard().unwrap().current_focus(),
        with_the_window,
        "a click on the Ilha leaves the keyboard where it was"
    );
    // the window stays where it is through everything a bar's Widgets do
    let unmoved = |k: &Koemawm| {
        assert_eq!(
            k.state.usable_area(&first),
            area,
            "the maximised window does not move"
        );
    };

    // a Widget more makes the bar wider, a Widget less narrower again, with its Desfoque
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"clock\"]\n",
    );
    let wider = koemawm.run_until(&mut shell, "the bars wider with a second clock", |k, s| {
        unmoved(k);
        k.islands(s, 1).filter(|bars| {
            bars.iter().all(|bar| bar[0].geometry.size.w > one) && blurred_over_the_whole(bars)
        })
    });
    for (bars, size) in wider.iter().zip([left, middle]) {
        let Rectangle { loc, size: bar_size } = bars[0].geometry;
        assert_eq!(loc.x, size.0 / 2 - bar_size.w / 2, "still centred");
    }
    island(&runtime_dir, one_clock);
    koemawm.run_until(&mut shell, "the bars back to one clock's width", |k, s| {
        unmoved(k);
        k.islands(s, 1).filter(|bars| {
            bars.iter().all(|bar| bar[0].geometry.size.w == one) && blurred_over_the_whole(bars)
        })
    });

    // with nothing to show (one keyboard layout), the bar is not drawn and keeps its room
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"keyboard_layout\"]\n",
    );
    koemawm.run_until(&mut shell, "the bars without a Desfoque", |k, s| {
        unmoved(k);
        k.islands(s, 1)
            .filter(|bars| bars.iter().flatten().all(|bar| bar.blur.is_none()))
    });
    koemawm.run_until(&mut shell, "nothing shown in the bars", |k, _| {
        unmoved(k);
        let screen = seen.screen();
        ["headless-1", "headless-2"]
            .iter()
            .all(|monitor| {
                let bar = island_window(&screen, "main", monitor);
                !bar.all("window").is_empty() && bar.names("label").is_empty()
            })
            .then_some(())
    });
    koemawm.idle(&mut shell);
    unmoved(&koemawm);
    assert_eq!(koemawm.state.space.element_location(&window), Some(area.loc));
    island(&runtime_dir, one_clock);
    koemawm.run_until(&mut shell, "the bars drawn again", |k, s| {
        unmoved(k);
        k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars))
    });

    // a Tema's own height, which the bar and its room follow up and down
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(
        themes.join("tall.css"),
        ".island { min-height: 56px; background: black; -koema-blur-strength: 0.5; }\n",
    )
    .unwrap();
    let high = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, height: i32| {
        koemawm.run_until(shell, what, |k, s| {
            (k.state.usable_area(&first).loc.y == 8 + height).then_some(())?;
            k.islands(s, 1).filter(|bars| {
                bars.iter().flatten().all(|bar| bar.geometry.size.h == height) && blurred_over_the_whole(bars)
            })
        })
    };
    std::fs::write(
        config.join("shell.toml"),
        "clock = \"24h\"\ntheme = \"tall.css\"\n",
    )
    .unwrap();
    high(&mut koemawm, &mut shell, "the bars 56 high, from the Tema", 56);
    std::fs::write(config.join("shell.toml"), "clock = \"24h\"\n").unwrap();
    high(&mut koemawm, &mut shell, "the bars back to Koema Escuro's 40", 40);

    // as wide as the monitor, with a clock in each Zona
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nwidth = \"full\"\nleft = [\"clock\"]\ncenter = [\"clock\"]\nright = [\"clock\"]\n",
    );
    koemawm.run_until(&mut shell, "the bars as wide as their monitors", |k, s| {
        k.islands(s, 1).filter(|bars| {
            bars.iter()
                .zip([left, middle])
                .all(|(bar, size)| bar[0].geometry == Rectangle::new((0, 8).into(), (size.0, 40).into()))
                && blurred_over_the_whole(bars)
        })
    });
    koemawm.run_until(&mut shell, "a clock in each Zona", |_, _| {
        let bar = island_window(&seen.screen(), "main", "headless-1");
        (bar.names("label").len() == 3).then_some(())
    });

    // a Tema's own height, on a bar as wide as the monitor too
    std::fs::write(
        config.join("shell.toml"),
        "clock = \"24h\"\ntheme = \"tall.css\"\n",
    )
    .unwrap();
    koemawm.run_until(&mut shell, "the bars 56 high, from the Tema", |k, s| {
        k.islands(s, 1).filter(|bars| {
            let tall =
                |bar: &IslandBar| bar.geometry.size.h == 56 && bar.blur.is_some_and(|b| b.strength == 4);
            bars.iter().flatten().all(tall) && blurred_over_the_whole(bars)
        })
    });
    std::fs::write(config.join("shell.toml"), "clock = \"24h\"\n").unwrap();
    let islands = koemawm.run_until(&mut shell, "the bars back to Koema Escuro's", |k, s| {
        k.islands(s, 1).filter(|bars| {
            bars.iter().flatten().all(|bar| bar.geometry.size.h == 40) && blurred_over_the_whole(bars)
        })
    });

    // a window in tela cheia goes in front of it
    let on_the_ilha = (100.0, 20.0);
    assert_eq!(
        koemawm.state.surface_under(on_the_ilha.into()).map(|(s, _)| s),
        Some(islands[0][0].surface.clone()),
        "the Ilha over a maximised window"
    );
    app.toplevel.set_fullscreen(None);
    app.sync(&mut koemawm, &mut shell);
    assert_eq!(koemawm.state.fullscreen_on(&first), Some(window.clone()));
    assert_eq!(
        koemawm.state.surface_under(on_the_ilha.into()).map(|(s, _)| s),
        window.toplevel().map(|toplevel| toplevel.wl_surface().clone()),
        "a fullscreen window over the Ilha"
    );
    drop(app);

    // an error keeps the Ilha in force, and shows in the faixa de erros
    let pid = shell.pid();
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nwidth = \"full\"\nleft = [\"clock\"]\nright = [\"nope\"]\n",
    );
    // the strip first: a look at the tree blocks while the shell waits on koemaWM to make it
    koemawm.run_until(&mut shell, "a strip on each monitor", |k, s| k.error_strips(s));
    koemawm.run_until(&mut shell, "the error in the faixa de erros", |_, _| {
        let strip = seen.screen().window("Faixa de erros do monitor headless-1");
        (strip.names("label").iter())
            .any(|line| line.starts_with("island.toml, linha 5: ") && line.contains("nope"))
            .then_some(())
    });
    let screen = seen.screen();
    assert_eq!(
        island_window(&screen, "main", "headless-1").names("label").len(),
        3,
        "the Ilha in force stays: {}",
        screen.dump()
    );
    assert!((koemawm.islands(&shell, 1)).is_some_and(|bars| bars[0][0].geometry.size.w == left.0));
    island(&runtime_dir, one_clock);
    koemawm.run_until(&mut shell, "fixed: no strip, a bar with one clock", |k, s| {
        k.no_error_strip().then_some(())?;
        k.islands(s, 1).filter(|bars| {
            bars.iter().all(|bar| bar[0].geometry.size.w == one) && blurred_over_the_whole(bars)
        })
    });
    assert_eq!(shell.pid(), pid, "nothing was restarted");

    // a monitor plugged in gets its own; one unplugged takes its own along
    let right = (1024, 768);
    koemawm.add_monitor("3", right);
    let islands = koemawm.run_until(
        &mut shell,
        "a bar of the Ilha on the monitor plugged in",
        |k, s| k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars)),
    );
    let Rectangle { loc, size } = islands[2][0].geometry;
    assert_eq!((loc.x, loc.y), (right.0 / 2 - size.w / 2, 8));
    koemawm.remove_monitor(&second);
    koemawm.run_until(
        &mut shell,
        "the shell lets go of the unplugged monitor's surfaces",
        |k, s| (k.shell_layer_surfaces(s) == 6).then_some(()),
    );
    assert!(koemawm.islands(&shell, 1).is_some(), "the others stay");
    assert_eq!(
        koemawm.layers(),
        [["koema-island", "koema-taskbar", "koema-wallpaper"]; 2],
        "the unplugged monitor's Ilha did not move to another monitor"
    );

    // a restarted shell brings it back
    let first_pid = shell.pid().unwrap();
    kill_process(Pid::from_raw(first_pid as i32).unwrap(), Signal::KILL).unwrap();
    koemawm.run_until(&mut shell, "a restarted shell's Ilha", |k, s| {
        s.pid().filter(|&pid| pid != first_pid)?;
        k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars))
    });

    // no bars, no Ilha: its room given back
    island(&runtime_dir, "bar = []\n");
    koemawm.run_until(&mut shell, "no Ilha", |k, s| k.islands(s, 0));
    koemawm.run_until(&mut shell, "the room given back to the windows", |k, _| {
        (k.state.usable_area(&first).loc.y == 0).then_some(())
    });
}

/// Two bars at the top stack in the file's order, the first nearest the
/// edge, also after only one of them changes, in place or made anew. With no `island.toml` the
/// default Ilha, drawn by its Áreas de Trabalho, keeps its room and its height, also
/// under a Tema written before the Ilha.
#[test]
fn two_bars_at_the_top_keep_the_files_order_and_the_default_ilha_keeps_its_room() {
    let runtime_dir = runtime_dir("ilha-order");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::remove_file(config.join("island.toml")).unwrap();
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let first = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the default Ilha", |k, s| k.islands(s, 1));
    koemawm.run_until(&mut shell, "the bar's Desfoque", |k, s| k.bars_with_blur(s, 3));
    koemawm.idle(&mut shell);
    let ilha = koemawm.islands(&shell, 1).unwrap();
    assert!(ilha[0][0].blur.is_some(), "its Áreas de Trabalho drawn");
    assert_eq!(ilha[0][0].geometry.size.h, 40);
    assert_eq!(koemawm.state.usable_area(&first).loc.y, 48, "its room kept");

    // a Tema that does not know the Ilha keeps its height
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(
        themes.join("old.css"),
        ".taskbar { min-height: 48px; background: black; -koema-blur-strength: 0.5; }\n",
    )
    .unwrap();
    std::fs::write(config.join("shell.toml"), "theme = \"old.css\"\n").unwrap();
    koemawm.run_until(&mut shell, "the old Tema", |k, s| k.bars_with_blur(s, 4));
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.islands(&shell, 1).unwrap()[0][0].geometry.size.h, 40);
    assert_eq!(koemawm.state.usable_area(&first).loc.y, 48);
    std::fs::write(config.join("shell.toml"), "").unwrap();

    // the widths tell the bars apart: one clock is narrower than two
    let bars = |a: &str, b: &str| format!("[[bar]]\nname = \"a\"\n{a}\n\n[[bar]]\nname = \"b\"\n{b}\n");
    let one = "right = [\"clock\"]";
    let two = "left = [\"clock\"]\nright = [\"clock\"]";
    let three = "left = [\"clock\"]\ncenter = [\"clock\"]\nright = [\"clock\"]";
    let stacked = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, narrow_first: bool| {
        let bars = koemawm.run_until(shell, what, |k, s| {
            k.islands(s, 2).filter(|bars| {
                let [a, b] = [&bars[0][0], &bars[0][1]];
                (a.geometry.size.w < b.geometry.size.w) == narrow_first
                    && (a.geometry.loc.y, b.geometry.loc.y) == (8, 8 + 40 + 8)
                    && blurred_over_the_whole(bars)
            })
        });
        assert_eq!(
            koemawm.state.usable_area(&first).loc.y,
            8 + 40 + 8 + 40,
            "both bars' room and gaps"
        );
        bars
    };
    island(&runtime_dir, &bars(one, two));
    stacked(
        &mut koemawm,
        &mut shell,
        "a, narrow, nearest the edge, then b",
        true,
    );
    island(&runtime_dir, &bars(one, three));
    stacked(&mut koemawm, &mut shell, "only b changed: a still first", true);
    island(&runtime_dir, &bars(two, three));
    stacked(&mut koemawm, &mut shell, "only a changed: a still first", true);
    island(&runtime_dir, &bars(&format!("width = \"full\"\n{one}"), two));
    let full = stacked(
        &mut koemawm,
        &mut shell,
        "a made anew full width: still first",
        false,
    );
    assert_eq!(full[0][0].geometry.size.w, size.0);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"b\"\nright = [\"clock\"]\n\n[[bar]]\nname = \"a\"\nleft = [\"clock\"]\nright = [\"clock\"]\n",
    );
    stacked(
        &mut koemawm,
        &mut shell,
        "the file's order changed: b, narrow, first",
        true,
    );
}

/// The Ilha's Áreas de Trabalho, read through the accessibility tree: each
/// monitor's own, in their places, the visible one marked, following koemaWM's shortcuts; a click
/// on one takes its monitor there.
#[test]
fn the_ilhas_areas_follow_koemawm_and_a_click_takes_the_monitor_there() {
    const KEY_W: u32 = 17;
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_D: u32 = 32;
    const KEY_LEFTALT: u32 = 56;
    const KEY_LEFT: u32 = 105;
    let runtime_dir = runtime_dir("ilha-areas");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\n",
    );
    let seen = Seen::start("shell-ilha-areas");
    let mut koemawm = Koemawm::new();
    let first = koemawm.add_monitor("1", (1280, 720));
    let second = koemawm.add_monitor("2", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the shortcuts act on the pointer's monitor while no window has the keyboard
    let time = koemawm.time();
    koemawm.state.pointer_motion((640.0, 360.0).into(), time);

    // the first monitor's bar, once its width is `wide`
    let bar = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, wide: &dyn Fn(i32) -> bool| {
        koemawm.run_until(shell, what, |k, s| {
            let bars = k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars))?;
            assert!(
                bars.iter().all(|bar| bar[0].geometry.size.h == 40),
                "Koema Escuro's height"
            );
            wide(bars[0][0].geometry.size.w).then(|| bars[0][0].geometry)
        })
    };
    // each monitor's entries, by their names, with which is marked
    let shows = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, marked: [&[bool]; 2]| {
        koemawm.run_until(shell, what, |_, _| {
            let screen = seen.screen();
            let entries = |monitor: &str| -> Vec<(String, bool)> {
                let bar = island_window(&screen, "main", monitor);
                (bar.all("toggle button").iter())
                    .map(|entry| (entry.name.clone(), entry.chosen))
                    .collect()
            };
            let wanted = |marked: &[bool]| -> Vec<(String, bool)> {
                (marked.iter().enumerate())
                    .map(|(i, &marked)| (format!("Área de Trabalho {}", i + 1), marked))
                    .collect()
            };
            (entries("headless-1") == wanted(marked[0]) && entries("headless-2") == wanted(marked[1]))
                .then_some(())
        })
    };

    let one = bar(&mut koemawm, &mut shell, "the Ilha drawn", &|_| true).size.w;
    shows(
        &mut koemawm,
        &mut shell,
        "one Área on each monitor",
        [&[true], &[true]],
    );
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    let two = bar(&mut koemawm, &mut shell, "a wider bar", &|w| w > one).size.w;
    shows(
        &mut koemawm,
        &mut shell,
        "the Área created on the first monitor only",
        [&[false, true], &[true]],
    );
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT]);
    shows(
        &mut koemawm,
        &mut shell,
        "the mark back on the first, switched with the keyboard",
        [&[true, false], &[true]],
    );
    // made after the visible one: between the two, where the list told it last
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    bar(&mut koemawm, &mut shell, "a bar wider still", &|w| w > two);
    shows(
        &mut koemawm,
        &mut shell,
        "the new Área in the middle, marked",
        [&[false, true, false], &[true]],
    );
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_W]);
    let geometry = bar(&mut koemawm, &mut shell, "the bar narrower again", &|w| w == two);
    shows(
        &mut koemawm,
        &mut shell,
        "the Área removed, the one before it shown",
        [&[true, false], &[true]],
    );

    // the second of two entries, on the first monitor (at x 0)
    let second_entry = (
        f64::from(geometry.loc.x) + f64::from(geometry.size.w) * 3.0 / 4.0,
        f64::from(geometry.loc.y + geometry.size.h / 2),
    );
    koemawm.click_until(
        &mut shell,
        second_entry,
        "the first monitor on its second Área, clicked",
        |k| k.state.workspaces[&first].visible == 1,
    );
    assert_eq!(
        koemawm.state.workspaces[&second].visible, 0,
        "the other monitor stays"
    );
    shows(
        &mut koemawm,
        &mut shell,
        "the clicked Área marked",
        [&[false, true], &[true]],
    );
    // a click on the visible one changes nothing, and leaves it marked
    koemawm.click(&mut shell, second_entry);
    shows(
        &mut koemawm,
        &mut shell,
        "the visible Área still marked",
        [&[false, true], &[true]],
    );
    assert_eq!(koemawm.state.workspaces[&first].visible, 1);
}

/// The Ilha's Áreas de Trabalho drawn by the library's view from sample
/// data, in a program that is not the Koema Shell.
#[test]
fn the_ilhas_areas_draw_sample_data_outside_the_shell() {
    let runtime_dir = runtime_dir("ilha-areas-preview");
    let seen = Seen::start("ilha-areas-preview");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let mut preview = started_as_the_shell(
        &runtime_dir,
        None,
        None,
        Some(&seen),
        &[
            "KOEMA_ISLAND_PREVIEW=1",
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "island_workspaces_preview",
        ],
    );
    let wanted = [("Área de Trabalho 1", false), ("Área de Trabalho 2", true)];
    koemawm.run_until(&mut preview, "the sample Áreas in the preview", |_, _| {
        let window = seen.screen().window("Prévia das Áreas de Trabalho");
        let entries = window.all("toggle button");
        let seen: Vec<_> = entries.iter().map(|e| (e.name.as_str(), e.chosen)).collect();
        (seen == wanted).then_some(())
    });
}

/// Not a test: what [`the_ilhas_areas_draw_sample_data_outside_the_shell`] starts.
#[test]
#[ignore]
fn island_workspaces_preview() {
    use gtk4::{self as gtk, prelude::*};
    if std::env::var_os("KOEMA_ISLAND_PREVIEW").is_none() {
        return;
    }
    gtk::init().unwrap();
    let areas = koema_shell::zones::island_workspaces(&[false, true], |_| {});
    let window = gtk::Window::builder()
        .title("Prévia das Áreas de Trabalho")
        .child(&areas)
        .build();
    window.present();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

/// The Ilha's clock drawn by the library's view from sample data, in a
/// program that is not the Koema Shell, as the Painel de Configurações' preview draws it.
#[test]
fn the_ilhas_clock_draws_sample_data_outside_the_shell() {
    let runtime_dir = runtime_dir("ilha-preview");
    let seen = Seen::start("ilha-preview");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let mut preview = started_as_the_shell(
        &runtime_dir,
        None,
        None,
        Some(&seen),
        &[
            "KOEMA_ISLAND_PREVIEW=1",
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "island_preview",
        ],
    );
    koemawm.run_until(&mut preview, "the sample time in the preview", |_, _| {
        seen.screen().window("Prévia da Ilha").says("12:34").then_some(())
    });
}

/// Not a test: what [`the_ilhas_clock_draws_sample_data_outside_the_shell`] starts, a GTK
/// program with the Ilha's view and no data source.
#[test]
#[ignore]
fn island_preview() {
    use gtk4::{self as gtk, prelude::*};
    if std::env::var_os("KOEMA_ISLAND_PREVIEW").is_none() {
        return;
    }
    gtk::init().unwrap();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content.add_css_class("island");
    let clock = koema_shell::zones::island_clock("12:34");
    content.append(&koema_shell::zones::island(
        koema_config::island::Width::Content,
        &[],
        &[],
        &[clock.upcast()],
    ));
    let window = gtk::Window::builder()
        .title("Prévia da Ilha")
        .child(&content)
        .build();
    window.present();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

impl Koemawm {
    /// The index of koemaWM's keyboard layout in force.
    fn layout_in_force(&self) -> u32 {
        let keyboard = self.state.seat.get_keyboard().unwrap();
        keyboard.modifier_state().serialized.layout_effective
    }
}

/// The Ilha's keyboard layout, read through the accessibility tree. Not
/// shown with one layout; shown once `koemawm.toml` has two, without a restart, with the code and
/// the full name in the tooltip, the variant too when two layouts share a code. It follows the
/// shortcut, and a click on it puts the next layout in force in koemaWM, the first after the last.
#[test]
fn the_ilhas_keyboard_layout_follows_koemawm_and_a_click_switches_to_the_next() {
    let runtime_dir = runtime_dir("ilha-keyboard");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"keyboard_layout\"]\n",
    );
    let layouts = |koemawm: &mut Koemawm, layouts: &str| {
        let toml =
            format!("[keyboard]\nlayouts = [{layouts}]\n\n[shortcuts]\nswitch_layout = \"Mod+Ctrl+Y\"\n");
        std::fs::write(config.join("koemawm.toml"), toml).unwrap();
        koemawm.state.load_config(&config);
        assert_eq!(koemawm.state.config_errors, vec![]);
    };
    let seen = Seen::start("shell-ilha-keyboard");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    layouts(&mut koemawm, "{ layout = \"us\" }");
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the Widget, once it shows `name`
    let widget = |name: &str| {
        let bar = island_window(&seen.screen(), "main", "headless-1");
        bar.find("button", name).cloned()
    };

    // one layout: nothing to switch to, nothing shown
    koemawm.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.islands(&shell, 1).unwrap()[0][0].blur, None, "not drawn");
    let bar = island_window(&seen.screen(), "main", "headless-1");
    assert!(
        !bar.all("window").is_empty() && bar.all("button").is_empty(),
        "{}",
        bar.dump()
    );

    // a second layout in the file shows it, without a restart
    let pid = shell.pid();
    layouts(
        &mut koemawm,
        "{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }",
    );
    let islands = koemawm.run_until(&mut shell, "the bar drawn", |k, s| {
        k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars))
    });
    assert_eq!(
        islands[0][0].geometry.size.h, 40,
        "the button keeps the Ilha's height"
    );
    let br = koemawm.run_until(&mut shell, "br on the Widget", |_, _| widget("br"));
    let tooltip = seen.description(&br);
    assert!(tooltip.starts_with("Portuguese (Brazil"), "{tooltip:?}");
    assert_eq!(shell.pid(), pid, "nothing was restarted");

    // the shortcut: Alt + Ctrl + Y
    koemawm.chord(&[56, 29, 21]);
    let us = koemawm.run_until(&mut shell, "us on the Widget", |_, _| widget("us"));
    assert_eq!(seen.description(&us), "English (US)");

    // two layouts with the same code show their variant; a click goes to the next one, in
    // koemaWM, and from the last back to the first
    layouts(
        &mut koemawm,
        "{ layout = \"us\", variant = \"intl\" }, { layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }",
    );
    let mut shown = koemawm.run_until(&mut shell, "us(intl), the first", |_, _| widget("us(intl)"));
    for (next, name) in [(1, "br"), (2, "us"), (0, "us(intl)")] {
        seen.click(&shown);
        shown = koemawm.run_until(&mut shell, name, |k, _| {
            (k.layout_in_force() == next).then_some(())?;
            widget(name)
        });
    }
}

/// The Ilha's keyboard layout drawn by the library's view from sample
/// data, in a program that is not the Koema Shell, as the Painel de Configurações' preview will.
#[test]
fn the_ilhas_keyboard_layout_draws_sample_data_outside_the_shell() {
    let runtime_dir = runtime_dir("ilha-keyboard-preview");
    let seen = Seen::start("ilha-keyboard-preview");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let mut preview = started_as_the_shell(
        &runtime_dir,
        None,
        None,
        Some(&seen),
        &[
            "KOEMA_ISLAND_PREVIEW=1",
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "keyboard_layout_preview",
        ],
    );
    let button = koemawm.run_until(&mut preview, "the sample layout in the preview", |_, _| {
        (seen.screen().window("Prévia do layout do teclado"))
            .find("button", "br")
            .cloned()
    });
    assert_eq!(seen.description(&button), "Portuguese (Brazil)");
}

/// Not a test: what [`the_ilhas_keyboard_layout_draws_sample_data_outside_the_shell`] starts,
/// a GTK program with the Widget's view and no data source.
#[test]
#[ignore]
fn keyboard_layout_preview() {
    use gtk4::{self as gtk, prelude::*};
    if std::env::var_os("KOEMA_ISLAND_PREVIEW").is_none() {
        return;
    }
    gtk::init().unwrap();
    let sample = koema_shell::keyboard_layout::Shown {
        text: "br".into(),
        tooltip: "Portuguese (Brazil)".into(),
    };
    let window = gtk::Window::builder()
        .title("Prévia do layout do teclado")
        .child(&koema_shell::zones::island_keyboard_layout(Some(&sample)))
        .build();
    window.present();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

/// The Ilha's title of the active window on two monitors, read through
/// the accessibility tree. It shows on the Ilha of the active window's monitor alone, cut with
/// the whole title in its tooltip, and follows the active window, its title and its monitor; with
/// no active window it is gone. A bar with only it is then not drawn, and keeps its room: the
/// maximised window never moves.
#[test]
fn the_ilhas_title_of_the_active_window_shows_on_its_monitor_alone() {
    let runtime_dir = runtime_dir("ilha-title");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"short\"]\n\n[widget.short]\ntype = \"window_title\"\nmax_length = 12\n",
    );
    let seen = Seen::start("shell-ilha-title");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let first = koemawm.add_monitor("1", size);
    koemawm.add_monitor("2", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "a bar of the Ilha on each monitor", |k, s| {
        k.islands(s, 1)
    });
    koemawm.idle(&mut shell);
    // which monitors' bars are drawn, as their Desfoque tells
    let drawn = |k: &Koemawm, s: &ShellSupervisor| {
        k.islands(s, 1)
            .map(|bars| bars.iter().map(|bars| bars[0].blur.is_some()).collect::<Vec<_>>())
    };
    assert_eq!(
        drawn(&koemawm, &shell),
        Some(vec![false, false]),
        "no window: not drawn"
    );
    let labels = |monitor: &str| {
        let bar = island_window(&seen.screen(), "main", monitor);
        bar.names("label")
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(labels("headless-1"), Vec::<String>::new());
    let area = koemawm.state.usable_area(&first);
    assert_eq!(area.loc.y, 8 + 40, "its room kept");

    // a maximised window on the first monitor: its title, cut, on that monitor's Ilha alone
    let whole = "Relatório de ações 🎵 final";
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", whole);
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window.clone(), (100, 100), false);
    app.toplevel.set_maximized();
    app.sync(&mut koemawm, &mut shell);
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    koemawm.run_until(&mut shell, "the first monitor's bar drawn", |k, s| {
        (drawn(k, s)? == [true, false]).then_some(())
    });
    koemawm.run_until(&mut shell, "the title on the first monitor's Ilha", |_, _| {
        (labels("headless-1") == ["Relatório de…"]).then_some(())
    });
    let screen = seen.screen();
    let title = island_window(&screen, "main", "headless-1");
    let title = title.find("label", "Relatório de…").unwrap();
    assert_eq!(seen.description(title), whole, "the whole title in the tooltip");
    assert_eq!(
        labels("headless-2"),
        Vec::<String>::new(),
        "not on the other monitor's"
    );
    assert_eq!(koemawm.state.usable_area(&first), area);
    assert_eq!(
        koemawm.state.space.element_location(&window),
        Some(area.loc),
        "the maximised window did not move when the bar was drawn"
    );

    // its title changes
    app.toplevel.set_title("Outro título".into());
    app.sync(&mut koemawm, &mut shell);
    koemawm.run_until(&mut shell, "the new title", |_, _| {
        (labels("headless-1") == ["Outro título"]).then_some(())
    });

    // a new maximum, saved: the Widget made anew shows the active window's title at once
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"short\"]\n\n[widget.short]\ntype = \"window_title\"\nmax_length = 5\n",
    );
    koemawm.run_until(&mut shell, "the title cut at 5", |_, _| {
        (labels("headless-1") == ["Outro…"]).then_some(())
    });

    // another window is the active one
    let _other = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Other", "Planilha");
    let other = (koemawm.state.space.elements())
        .find(|w| **w != window)
        .unwrap()
        .clone();
    koemawm.state.space.map_element(other.clone(), (200, 200), false);
    assert_eq!(koemawm.state.focused_window(), Some(other.clone()));
    koemawm.run_until(&mut shell, "the other window's title", |_, _| {
        (labels("headless-1") == ["Plani…"]).then_some(())
    });

    // the active window goes to the other monitor, and its title with it
    koemawm
        .state
        .space
        .map_element(other.clone(), (size.0 + 100, 100), false);
    koemawm.run_until(&mut shell, "only the second monitor's bar drawn", |k, s| {
        (drawn(k, s)? == [false, true]).then_some(())
    });
    koemawm.run_until(&mut shell, "the title on the second monitor's Ilha", |_, _| {
        (labels("headless-2") == ["Plani…"]).then_some(())
    });
    assert_eq!(
        labels("headless-1"),
        Vec::<String>::new(),
        "gone from the first's"
    );

    // no active window: gone, the bars not drawn, their room kept
    koemawm.state.minimize_window(&other);
    koemawm.state.minimize_window(&window);
    assert_eq!(koemawm.state.focused_window(), None);
    koemawm.run_until(&mut shell, "no bar drawn", |k, s| {
        (drawn(k, s)? == [false, false]).then_some(())
    });
    assert_eq!(labels("headless-1"), Vec::<String>::new());
    assert_eq!(labels("headless-2"), Vec::<String>::new());
    assert_eq!(koemawm.state.usable_area(&first), area, "its room kept");
}

/// The Ilha's title of the active window drawn by the library's view from
/// sample data, in a program that is not the Koema Shell, with the whole title in its tooltip.
#[test]
fn the_ilhas_window_title_draws_sample_data_outside_the_shell() {
    let runtime_dir = runtime_dir("ilha-title-preview");
    let seen = Seen::start("ilha-title-preview");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let mut preview = started_as_the_shell(
        &runtime_dir,
        None,
        None,
        Some(&seen),
        &[
            "KOEMA_ISLAND_PREVIEW=1",
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "window_title_preview",
        ],
    );
    koemawm.run_until(&mut preview, "the sample title in the preview", |_, _| {
        let screen = seen.screen().window("Prévia da Ilha");
        let title = screen.find("label", "Relatório de…")?;
        (seen.description(title) == "Relatório de ações").then_some(())
    });
}

/// Not a test: what [`the_ilhas_window_title_draws_sample_data_outside_the_shell`] starts, a
/// GTK program with the view and no data source.
#[test]
#[ignore]
fn window_title_preview() {
    use gtk4::{self as gtk, prelude::*};
    use koema_shell::window_title::Title;
    if std::env::var_os("KOEMA_ISLAND_PREVIEW").is_none() {
        return;
    }
    gtk::init().unwrap();
    let title = koema_shell::zones::island_window_title(Some(&Title {
        shown: "Relatório de…".into(),
        whole: "Relatório de ações".into(),
    }));
    let window = gtk::Window::builder()
        .title("Prévia da Ilha")
        .child(&title)
        .build();
    window.present();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

/// A bar's `monitors`. Each of two monitors shows its own bar besides the
/// one for all: the first by its make, model and serial, as GDK reads them from koemaWM's
/// `wl_output`, and the second, which gives no serial, by its connector; a monitor named but not
/// connected is no error. The named bar is first in the file, so it ends nearest the edge only
/// if the bars are all made anew when the monitor's identity arrives after the monitor. Plugged
/// in later, and again on another connector, the first monitor gets its bar back.
#[test]
fn each_monitor_shows_the_bars_that_name_it() {
    let runtime_dir = runtime_dir("ilha-monitors");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("shell.toml"), "clock = \"24h\"\n").unwrap();
    island(
        &runtime_dir,
        "[[bar]]\nname = \"dell\"\nwidth = \"full\"\nleft = [\"workspaces\", \"keyboard_layout\", \"window_title\"]\nright = [\"clock\"]\n\
         monitors = [{ make = \"Dell Inc.\", model = \"DELL U2720Q\", serial = \"A1\" }]\n\n\
         [[bar]]\nname = \"second\"\nright = [\"clock\", \"clock\"]\n\
         monitors = [{ connector = \"DP-2\" }, { connector = \"HDMI-A-9\" }]\n\n\
         [[bar]]\nname = \"all\"\nright = [\"clock\"]\n",
    );
    let dell = ["Dell Inc.", "DELL U2720Q", "A1"];
    let (dell_size, second_size) = ((1280, 720), (1024, 768));
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor_as("DP-2", ["Koema", "Headless", ""], second_size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    // the second monitor: its bar with two clocks, then the bar for all with one
    let own = |bars: &[IslandBar]| bars[0].geometry.size.w > bars[1].geometry.size.w;
    koemawm.run_until(
        &mut shell,
        "the second monitor's own bar, then the one for all",
        |k, s| {
            k.islands_each(s, &[2])
                .filter(|bars| own(&bars[0]) && blurred_over_the_whole(bars))
        },
    );
    let pid = shell.pid();

    let shows_its_own = |k: &Koemawm, s: &ShellSupervisor| {
        k.no_error_strip().then_some(())?;
        k.islands_each(s, &[2, 2]).filter(|bars| {
            let [second, dell] = [&bars[0], &bars[1]];
            dell[0].geometry.size.w == dell_size.0
                && dell[1].geometry.size.w == second[1].geometry.size.w
                && own(second)
                && second[0].geometry.size.w != second_size.0
                && blurred_over_the_whole(bars)
        })
    };
    let first = koemawm.add_monitor_as("DP-1", dell, dell_size);
    let islands = koemawm.run_until(&mut shell, "the Dell plugged in shows its own bar", shows_its_own);
    assert_eq!(
        islands[1][0].geometry.loc.y, 8,
        "the file's first bar nearest the edge"
    );

    koemawm.remove_monitor(&first);
    koemawm.add_monitor_as("HDMI-A-1", dell, dell_size);
    koemawm.run_until(
        &mut shell,
        "the Dell on another connector keeps its bar",
        shows_its_own,
    );
    assert_eq!(
        shell.pid(),
        pid,
        "the bars made as a serial arrives never crashed the shell"
    );
}

/// The Ilha's media Widget, read and clicked through the accessibility
/// tree, with the shell on a private bus where a fake player plays. It shows the title and the
/// artists, a button the player cannot answer dimmed; the middle one pauses, and paused the
/// Widget stays with the button to continue; previous and next reach the player. When the player
/// closes, the Widget is gone and a bar with only it is not drawn.
#[test]
fn the_ilhas_media_shows_what_plays_and_its_buttons_reach_the_player() {
    use fake_player::{FakePlayer, State, song};
    let runtime_dir = runtime_dir("ilha-media");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    let bus = Bus::start("ilha-media");
    let player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        State {
            can_go_previous: false,
            ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
        },
    );
    let seen = Seen::start("shell-ilha-media");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let button = |name: &str| bar().find("button", name).cloned();

    koemawm.run_until(&mut shell, "the bar drawn", |k, s| {
        k.islands(s, 1).filter(|bars| blurred_over_the_whole(bars))
    });
    let song = "Águas de Março – Elis Regina, Tom Jobim";
    koemawm.run_until(&mut shell, "the song on the Widget", |_, _| {
        bar().find("label", song).cloned()
    });
    assert!(
        !button("Anterior").unwrap().sensitive,
        "dimmed: the player cannot"
    );
    assert!(button("Próxima").unwrap().sensitive);
    assert_eq!(
        koemawm.islands(&shell, 1).unwrap()[0][0].geometry.size.h,
        40,
        "the buttons keep the Ilha's height"
    );

    seen.click(&button("Pausar").unwrap());
    koemawm.run_until(&mut shell, "the player asked to pause", |_, _| {
        (player.calls() == ["Pause"]).then_some(())
    });
    player.set(|state| state.status = "Paused");
    let resume = koemawm.run_until(&mut shell, "paused: the button to continue", |_, _| {
        button("Continuar")
    });
    assert!(bar().find("label", song).is_some(), "paused, the Widget stays");
    seen.click(&resume);
    seen.click(&button("Próxima").unwrap());
    koemawm.run_until(&mut shell, "the player asked to play and go on", |_, _| {
        (player.calls() == ["Pause", "Play", "Next"]).then_some(())
    });

    player.quit();
    koemawm.run_until(&mut shell, "the Widget gone, the bar not drawn", |k, s| {
        (k.islands(s, 1)?[0][0].blur.is_none() && bar().all("button").is_empty()).then_some(())
    });
}

/// With no session bus the media Widget is gone, and the shell is up.
#[test]
fn without_a_session_bus_the_ilhas_media_is_gone_and_the_shell_stays_up() {
    let runtime_dir = runtime_dir("ilha-media-no-bus");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    let seen = Seen::start("shell-ilha-media-no-bus");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let pid = shell.pid();
    koemawm.idle(&mut shell);
    assert_eq!(koemawm.islands(&shell, 1).unwrap()[0][0].blur, None, "not drawn");
    let bar = island_window(&seen.screen(), "main", "headless-1");
    assert!(
        !bar.all("window").is_empty() && bar.all("button").is_empty(),
        "{}",
        bar.dump()
    );
    assert_eq!(shell.pid(), pid, "nothing was restarted");
    assert!(is_koema_shell(&koemawm, &shell));
}

/// The Ilha's media Widget drawn by the library's view from sample data,
/// in a program that is not the Koema Shell, with the whole text in its tooltip.
#[test]
fn the_ilhas_media_draws_sample_data_outside_the_shell() {
    let runtime_dir = runtime_dir("ilha-media-preview");
    let seen = Seen::start("ilha-media-preview");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let mut preview = started_as_the_shell(
        &runtime_dir,
        None,
        None,
        Some(&seen),
        &[
            "KOEMA_ISLAND_PREVIEW=1",
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "media_preview",
        ],
    );
    let screen = koemawm.run_until(&mut preview, "the sample song in the preview", |_, _| {
        let screen = seen.screen().window("Prévia da mídia");
        let title = screen.find("label", "Águas de Março – Elis…")?;
        (seen.description(title) == "Águas de Março – Elis Regina").then_some(screen)
    });
    let sensitive = |name: &str| screen.find("button", name).map(|button| button.sensitive);
    assert_eq!(
        [sensitive("Anterior"), sensitive("Pausar"), sensitive("Próxima")],
        [Some(false), Some(true), Some(true)]
    );
}

/// Not a test: what [`the_ilhas_media_draws_sample_data_outside_the_shell`] starts, a GTK
/// program with the view and no data source.
#[test]
#[ignore]
fn media_preview() {
    use gtk4::{self as gtk, prelude::*};
    use koema_shell::{media::Shown, window_title::Title};
    if std::env::var_os("KOEMA_ISLAND_PREVIEW").is_none() {
        return;
    }
    gtk::init().unwrap();
    let sample = Shown {
        text: Title {
            shown: "Águas de Março – Elis…".into(),
            whole: "Águas de Março – Elis Regina".into(),
        },
        playing: true,
        previous: false,
        play_pause: true,
        next: true,
    };
    let window = gtk::Window::builder()
        .title("Prévia da mídia")
        .child(&koema_shell::zones::island_media(Some(&sample), |_| {}))
        .build();
    window.present();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

/// The Ilha's volume, read through the accessibility tree, with the shell
/// pointed at a private sound server. It shows the default output's volume and follows another
/// program's changes and a change of default output; the wheel moves it 5% a step, stopping at
/// 100%, and a click mutes and another unmutes, on the server.
#[test]
fn the_ilhas_volume_follows_the_sound_server_and_the_wheel_and_a_click_change_it() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let runtime_dir = runtime_dir("ilha-volume");
    let Some(sound) = private_sound::Sound::start("runtime-ilha-volume", &["a", "b"]) else {
        return;
    };
    let volume = |sink: &str| sound.pactl(&["get-sink-volume", sink]);
    let muted = |sink: &str| sound.pactl(&["get-sink-mute", sink]).contains("yes");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
    let seen = Seen::start("shell-ilha-volume");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    sound.pactl(&["set-sink-volume", "a", "90%"]);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the Widget, once its tooltip says `tooltip`
    let widget = |tooltip: &str| {
        let bar = island_window(&seen.screen(), "main", "headless-1");
        (bar.find("button", "Volume"))
            .filter(|button| seen.description(button) == tooltip)
            .cloned()
    };
    let shown = koemawm.run_until(&mut shell, "90% on the Widget", |_, _| widget("Volume: 90%"));
    assert!(shown.sensitive);
    assert!(island_window(&seen.screen(), "main", "headless-1").says("90%"));
    let bar = koemawm.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
    let geometry = bar[0][0].geometry;
    let centre = geometry.loc.to_f64() + geometry.size.to_f64().downscale(2.0).to_point();

    // the wheel over it (up is negative), 5% a notch, up to 100% and no further; an event as
    // libinput sends it, 120 a whole notch and 15 for each 120
    let wheel = |koemawm: &mut Koemawm, v120: i32| {
        let time = koemawm.time();
        koemawm.state.pointer_motion(centre, time);
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, f64::from(v120) * 15.0 / 120.0)
            .v120(Axis::Vertical, v120);
        koemawm.state.pointer_axis(frame);
    };
    wheel(&mut koemawm, 120);
    koemawm.run_until(&mut shell, "85% on the server", |_, _| {
        volume("a").contains(" 85% ").then_some(())
    });
    koemawm.run_until(&mut shell, "85% on the Widget", |_, _| widget("Volume: 85%"));
    // a high-resolution wheel's notch, in quarters, is one step too
    for _ in 0..4 {
        wheel(&mut koemawm, -30);
    }
    koemawm.run_until(&mut shell, "90% on the server", |_, _| {
        volume("a").contains(" 90% ").then_some(())
    });
    for percent in [" 95% ", " 100% "] {
        wheel(&mut koemawm, -120);
        koemawm.run_until(&mut shell, percent, |_, _| {
            volume("a").contains(percent).then_some(())
        });
    }
    wheel(&mut koemawm, -120);
    koemawm.idle(&mut shell);
    assert!(volume("a").contains(" 100% "), "stops at 100%");

    // a click mutes, another unmutes
    let shown = koemawm.run_until(&mut shell, "100% on the Widget", |_, _| widget("Volume: 100%"));
    seen.click(&shown);
    koemawm.run_until(&mut shell, "muted on the server", |_, _| muted("a").then_some(()));
    let shown = koemawm.run_until(&mut shell, "muted on the Widget", |_, _| {
        widget("Volume: 100%, mudo")
    });
    seen.click(&shown);
    koemawm.run_until(&mut shell, "unmuted on the server", |_, _| {
        (!muted("a")).then_some(())
    });
    koemawm.run_until(&mut shell, "unmuted on the Widget", |_, _| widget("Volume: 100%"));

    // another program's change, and a new default output
    sound.pactl(&["set-sink-volume", "a", "40%"]);
    koemawm.run_until(&mut shell, "40% on the Widget", |_, _| widget("Volume: 40%"));
    sound.pactl(&["set-sink-volume", "b", "70%"]);
    sound.set_default("b");
    koemawm.run_until(&mut shell, "the new default output", |_, _| widget("Volume: 70%"));
}

/// The volume Widget's tooltip comes with the pointer over it and goes with the wheel and with
/// the pointer leaving, after two clicks, none left behind. GTK takes a tooltip down by destroying its
/// xdg_popup, then commits the surface with no buffer, which the protocol allows (the surface
/// keeps its role); Smithay's popup pre-commit hook reports that commit as an error,
/// "surface missing from known popups" (Smithay/smithay#2307). That report is the only error
/// koemaWM may give here: never one of a lost grab, nor anything else.
#[test]
fn the_ilhas_volume_tooltip_comes_and_goes_and_koemawm_reports_no_other_error() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    use tracing_subscriber::{filter::LevelFilter, util::SubscriberInitExt};
    let runtime_dir = runtime_dir("ilha-volume-dica");
    let Some(sound) = private_sound::Sound::start("runtime-ilha-volume-dica", &["a"]) else {
        return;
    };
    let sound = &sound;
    // koemaWM's errors, of the dispatch in this thread, in a file
    let log = runtime_dir.join("koemawm-errors.log");
    let _errors = tracing_subscriber::fmt()
        .with_max_level(LevelFilter::ERROR)
        .with_writer(std::fs::File::create(&log).unwrap())
        .with_ansi(false)
        .with_file(true)
        .with_line_number(true)
        .finish()
        .set_default();
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    sound.pactl(&["set-sink-volume", "a", "55%"]);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    let bar = koemawm.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
    let (geometry, surface) = (bar[0][0].geometry, &bar[0][0].surface);
    let centre = geometry.loc.to_f64() + geometry.size.to_f64().downscale(2.0).to_point();
    let tooltips = |count: usize| {
        move |_: &Koemawm, _: &ShellSupervisor| {
            (PopupManager::popups_for_surface(surface).count() == count).then_some(())
        }
    };
    let muted = |yes: bool| {
        move |_: &Koemawm, _: &ShellSupervisor| {
            let mute = sound.pactl(&["get-sink-mute", "a"]);
            mute.contains(if yes { "yes" } else { "no" }).then_some(())
        }
    };
    let pointer_to = |koemawm: &mut Koemawm, at: (f64, f64)| {
        let time = koemawm.time();
        koemawm.state.pointer_motion(at.into(), time);
    };
    // from off the Ilha, so that GTK shows the tooltip again
    let hover = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        pointer_to(koemawm, (900.0, 400.0));
        pointer_to(koemawm, centre.into());
        koemawm.run_until(shell, "the tooltip over the volume", tooltips(1));
    };

    hover(&mut koemawm, &mut shell);
    let time = koemawm.time();
    let notch = AxisFrame::new(time)
        .source(AxisSource::Wheel)
        .value(Axis::Vertical, 15.0)
        .v120(Axis::Vertical, 120);
    koemawm.state.pointer_axis(notch);
    koemawm.run_until(&mut shell, "50% on the server", |_, _| {
        sound
            .pactl(&["get-sink-volume", "a"])
            .contains(" 50% ")
            .then_some(())
    });
    koemawm.run_until(&mut shell, "the wheel takes the tooltip down", tooltips(0));

    hover(&mut koemawm, &mut shell);
    koemawm.press_and_release(centre.into());
    koemawm.run_until(&mut shell, "muted on the server", muted(true));
    koemawm.press_and_release(centre.into());
    koemawm.run_until(&mut shell, "unmuted on the server", muted(false));
    hover(&mut koemawm, &mut shell);
    pointer_to(&mut koemawm, (900.0, 400.0));
    koemawm.run_until(&mut shell, "no tooltip once the pointer left", tooltips(0));
    koemawm.idle(&mut shell);
    assert_eq!(
        PopupManager::popups_for_surface(surface).count(),
        0,
        "a tooltip left behind"
    );

    let log = std::fs::read_to_string(&log).unwrap();
    let errors: Vec<_> = log.lines().collect();
    // Smithay at this rev reports each tooltip taken down (its issue 2307). That the report came
    // is not asserted: with the other tests' threads running, the capture sometimes gets none.
    let known = "src/wayland/shell/xdg/mod.rs:2067: surface missing from known popups";
    assert!(errors.iter().all(|error| error.contains(known)), "{log}");
}

/// The bar's alternador de Áreas de Trabalho follows koemaWM on its monitor,
/// a click and the wheel go to another Área, and `shell.toml` takes it off and puts it back.
#[test]
fn the_bars_alternador_follows_the_areas_and_a_click_the_wheel_and_the_key_change_it() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_D: u32 = 32;
    const KEY_LEFTALT: u32 = 56;
    let runtime_dir = runtime_dir("alternador");
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    // an Ilha without its own Áreas: every toggle button on screen is the bar's
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\n");
    let seen = Seen::start("shell-alternador");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let first = koemawm.add_monitor("1", size);
    let second = koemawm.add_monitor("2", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the shortcuts act on the pointer's monitor while no window has the keyboard
    let time = koemawm.time();
    koemawm.state.pointer_motion((640.0, 360.0).into(), time);
    koemawm.run_until(&mut shell, "the bars", |k, s| k.bars_with_blur(s, 3));
    let entries = |monitor: &str| -> Vec<(String, bool)> {
        let bar = seen
            .screen()
            .window(&format!("Barra de Tarefas do monitor {monitor}"));
        (bar.all("toggle button").iter())
            .map(|entry| (entry.name.clone(), entry.chosen))
            .collect()
    };
    let shows = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, marked: [&[bool]; 2]| {
        koemawm.run_until(shell, what, |_, _| {
            let wanted = |marked: &[bool]| -> Vec<(String, bool)> {
                (marked.iter().enumerate())
                    .map(|(i, &marked)| (format!("Área de Trabalho {}", i + 1), marked))
                    .collect()
            };
            (entries("headless-1") == wanted(marked[0]) && entries("headless-2") == wanted(marked[1]))
                .then_some(())
        })
    };
    shows(
        &mut koemawm,
        &mut shell,
        "one Área on each bar",
        [&[true], &[true]],
    );
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    shows(
        &mut koemawm,
        &mut shell,
        "the new Área on the first bar only",
        [&[false, true], &[true]],
    );

    let entry = |name: &str| {
        let screen = seen.screen().window("Barra de Tarefas do monitor headless-1");
        screen.find("toggle button", name).cloned().expect("the entry")
    };
    seen.click(&entry("Área de Trabalho 1"));
    koemawm.run_until(&mut shell, "the first Área shown, clicked", |k, _| {
        (k.state.workspaces[&first].visible == 0).then_some(())
    });
    shows(
        &mut koemawm,
        &mut shell,
        "the clicked Área marked",
        [&[true, false], &[true]],
    );
    assert_eq!(koemawm.state.workspaces[&second].visible, 0);

    // the wheel over the alternador: down to the next, up to the one before, stopping at the ends
    let (x, y, w, h) = seen.extents(&entry("Área de Trabalho 1"));
    let over = (f64::from(x + w / 2), f64::from(size.1 - 48 + y + h / 2));
    let wheel = |koemawm: &mut Koemawm, v120: i32| {
        let time = koemawm.time();
        koemawm.state.pointer_motion(over.into(), time);
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, f64::from(v120) * 15.0 / 120.0)
            .v120(Axis::Vertical, v120);
        koemawm.state.pointer_axis(frame);
    };
    for (notch, visible, what) in [
        (120, 1, "down, the next"),
        (120, 1, "down at the last, nothing"),
        (-120, 0, "up, the one before"),
        (-120, 0, "up at the first, nothing"),
    ] {
        wheel(&mut koemawm, notch);
        koemawm.idle(&mut shell);
        koemawm.run_until(&mut shell, what, |k, _| {
            (k.state.workspaces[&first].visible == visible).then_some(())
        });
        let marked: &[bool] = if visible == 1 {
            &[false, true]
        } else {
            &[true, false]
        };
        shows(&mut koemawm, &mut shell, what, [marked, &[true]]);
    }

    // shell.toml takes it off every bar and puts it back, with no restart
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("shell.toml"), "workspace_switcher = false\n").unwrap();
    shows(
        &mut koemawm,
        &mut shell,
        "no alternador on either bar",
        [&[], &[]],
    );
    std::fs::write(config.join("shell.toml"), "workspace_switcher = true\n").unwrap();
    shows(
        &mut koemawm,
        &mut shell,
        "back on both",
        [&[true, false], &[true]],
    );
}

/// The pointer resting on an open app's icon shows the prévia de janela, with
/// a picture of each window taken again and again while it is shown; a click on one brings its
/// window, its X closes the window, and nothing is asked of koemaWM once the preview is gone.
#[test]
fn the_previa_de_janela_shows_live_pictures_brings_a_window_and_closes_one() {
    let runtime_dir = runtime_dir("previa");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-previa");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let _first = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Primeira");
    let mut second_app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Segunda");
    let second = koemawm.state.focused_window().expect("the second window");
    // a window of another app, with the keyboard: neither of the two is the active one
    let _other = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Outro", "Outra");
    assert_ne!(koemawm.state.focused_window(), Some(second.clone()));
    // what koemaWM's loop does at each redraw check, where the pictures are taken. The preview
    // is watched from koemaWM, as a popup of the bar: GTK waits for koemaWM while it shows one,
    // and the screen reader's questions, which wait for GTK, are asked only once it is up.
    let mut screen = camera::Screen::new(&output);
    type Done<'a> = &'a dyn Fn(&Koemawm, &ShellSupervisor) -> bool;
    let mut until = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, done: Done| {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            koemawm.turn(shell);
            screen.frame(&mut koemawm.state, false);
            if done(koemawm, shell) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: not within {TIMEOUT:?}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    macro_rules! a_while {
        () => {
            let wait = Instant::now() + Duration::from_millis(800);
            until(&mut koemawm, &mut shell, "a while", &|_, _| {
                Instant::now() > wait
            });
        };
    }
    let shown = |name: &str| seen.screen().find("button", name).cloned();
    let point = |koemawm: &mut Koemawm, at: (f64, f64)| {
        let time = koemawm.time();
        koemawm.state.pointer_motion(at.into(), time);
    };

    // the Menu Iniciar button and the two icons, each 44 wide, centred together: the icon of the
    // two windows is in the middle, named after its first window as an app with no app file is
    let icon = (f64::from(size.0) / 2.0, f64::from(size.1 - 24));
    let away = (300.0, 300.0);
    a_while!();
    assert_eq!(
        koemawm.state.thumbnails_taken, 0,
        "no picture while no preview is shown"
    );
    assert_eq!(koemawm.bar_menus(&shell), 0);

    point(&mut koemawm, icon);
    until(&mut koemawm, &mut shell, "the preview", &|k, s| {
        k.bar_menus(s) == 1
    });
    until(&mut koemawm, &mut shell, "a picture of each", &|k, _| {
        k.state.thumbnails_taken >= 2
    });
    let taken = koemawm.state.thumbnails_taken;
    until(&mut koemawm, &mut shell, "taken again and again", &|k, _| {
        k.state.thumbnails_taken >= taken + 6
    });
    for name in ["Segunda", "Fechar Primeira", "Fechar Segunda"] {
        assert!(
            shown(name).is_some(),
            "{name} in the preview:\n{}",
            seen.screen().dump()
        );
    }

    // a click on a window's entry brings that window, and the preview goes
    // with the pointer, as the user does: off the icon, across the gap, resting on the entry
    // of the second window, the one on the right
    let entry = |koemawm: &Koemawm, shell: &ShellSupervisor| {
        let popup = koemawm.bar_popups(shell)[0];
        (
            popup.loc.x + popup.size.w * 3 / 4,
            popup.loc.y + popup.size.h / 2,
            popup,
        )
    };
    let (x, y, first_popup) = entry(&koemawm, &shell);
    point(&mut koemawm, (f64::from(x), f64::from(y)));
    a_while!();
    assert_eq!(koemawm.bar_menus(&shell), 1, "it stays with the pointer on it");
    koemawm.press_and_release_button((f64::from(x), f64::from(y)), BTN_LEFT);
    until(
        &mut koemawm,
        &mut shell,
        "the second window with the keyboard",
        &|k, s| k.state.focused_window().as_ref() == Some(&second) && k.bar_menus(s) == 0,
    );
    point(&mut koemawm, away);
    a_while!();
    let taken = koemawm.state.thumbnails_taken;
    a_while!();
    assert_eq!(
        koemawm.state.thumbnails_taken, taken,
        "no picture once the preview is gone"
    );

    // the X of a window closes it; the preview stays with the other
    point(&mut koemawm, icon);
    until(&mut koemawm, &mut shell, "the preview again", &|k, s| {
        k.bar_menus(s) == 1
    });
    // its X is clicked where the first showing had it: once the popup is as big as then and its
    // pictures came again, not after a set time
    let taken = koemawm.state.thumbnails_taken;
    until(&mut koemawm, &mut shell, "the preview as before", &|k, s| {
        k.bar_popups(s).first() == Some(&first_popup) && k.state.thumbnails_taken >= taken + 2
    });
    a_while!();
    assert!(shown("Fechar Segunda").is_some());
    // its X, at the top right corner of the entry on the right, with the pointer
    let (_, _, popup) = entry(&koemawm, &shell);
    let x_button = (
        f64::from(popup.loc.x + popup.size.w - 26),
        f64::from(popup.loc.y + 26),
    );
    point(&mut koemawm, x_button);
    a_while!();
    koemawm.press_and_release_button(x_button, BTN_LEFT);
    // the app hears of it once koemaWM and the shell ran, not after a set time
    let deadline = Instant::now() + TIMEOUT;
    while !second_app.sync(&mut koemawm, &mut shell).asked_to_close {
        assert!(Instant::now() < deadline, "asked to close by its X: never");
        let tick = Instant::now() + Duration::from_millis(50);
        until(&mut koemawm, &mut shell, "a tick", &|_, _| Instant::now() > tick);
    }
    drop(second_app);
    until(&mut koemawm, &mut shell, "the second window gone", &|k, _| {
        k.state.space.elements().count() == 2
    });
    until(
        &mut koemawm,
        &mut shell,
        "the preview with the other window only",
        &|_, _| shown("Segunda").is_none() && shown("Fechar Primeira").is_some(),
    );
    a_while!();
    assert_eq!(
        koemawm.bar_menus(&shell),
        1,
        "the preview stays with the other window"
    );

    point(&mut koemawm, away);
    until(&mut koemawm, &mut shell, "the preview gone", &|k, s| {
        k.bar_menus(s) == 0
    });

    // a click on the icon acts without it: the bar makes the icon anew under the pointer, and
    // still no preview comes until the pointer left and came back
    point(&mut koemawm, icon);
    until(&mut koemawm, &mut shell, "the preview once more", &|k, s| {
        k.bar_menus(s) == 1
    });
    koemawm.press_and_release_button(icon, BTN_LEFT);
    until(
        &mut koemawm,
        &mut shell,
        "the preview gone at the click",
        &|k, s| k.bar_menus(s) == 0,
    );
    for _ in 0..2 {
        a_while!();
        assert_eq!(
            koemawm.bar_menus(&shell),
            0,
            "no preview after a click on the icon"
        );
    }
    // the right button opens the icon's menu alone
    point(&mut koemawm, away);
    a_while!();
    point(&mut koemawm, icon);
    until(
        &mut koemawm,
        &mut shell,
        "the preview before the menu",
        &|k, s| k.bar_menus(s) == 1,
    );
    let asked = koemawm.state.thumbnails_asked;
    koemawm.press_and_release_button(icon, BTN_RIGHT);
    // the menu takes the keyboard once the shell drew it: no set time says when
    until(&mut koemawm, &mut shell, "the menu with the keyboard", &|k, _| {
        let keyboard = k.state.seat.get_keyboard().unwrap().current_focus();
        matches!(keyboard, Some(KeyboardFocusTarget::Surface(_)))
    });
    a_while!();
    assert_eq!(koemawm.bar_menus(&shell), 1, "the menu, without the preview");
    a_while!();
    assert_eq!(koemawm.bar_menus(&shell), 1, "no preview over the menu");
    assert!(
        koemawm.state.thumbnails_asked <= asked + 2,
        "and no picture asked for"
    );
}

/// With more apps than it holds, the bar stays as wide as its monitor, with
/// its right end on the screen: the icons that do not fit are cut.
#[test]
fn a_bar_with_more_apps_than_it_holds_stays_within_its_monitor() {
    let runtime_dir = runtime_dir("barra-cheia");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let _windows: Vec<_> = (0..40)
        .map(|n| {
            let app = format!("org.koemaos.App{n}");
            TestWindow::open(&mut koemawm, &mut shell, &app, &format!("Janela {n}"))
        })
        .collect();
    koemawm.idle(&mut shell);
    koemawm.idle(&mut shell);
    let bars: Vec<_> = koemawm.bars(&shell).into_iter().flatten().collect();
    assert_eq!(bars.len(), 1);
    assert_eq!(bars[0].geometry.size.w, size.0, "{:?}", bars[0].geometry);
}

/// An app of many windows scrolls its prévia de janela within its monitor,
/// and under the lock screen koemaWM takes no picture and the Koema Shell stops asking.
#[test]
fn the_previa_de_janela_fits_its_monitor_and_stops_at_the_lock_screen() {
    let runtime_dir = runtime_dir("previa-muitas");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let mut windows: Vec<_> = (0..8)
        .map(|n| {
            TestWindow::open(
                &mut koemawm,
                &mut shell,
                "org.koemaos.TestApp",
                &format!("Janela {n}"),
            )
        })
        .collect();
    let mut screen = camera::Screen::new(&output);
    let icon = (f64::from(size.0) / 2.0 + ICON, f64::from(size.1 - 24));
    let time = koemawm.time();
    koemawm.state.pointer_motion(icon.into(), time);
    let deadline = Instant::now() + TIMEOUT;
    while koemawm.state.thumbnails_taken < 16 {
        assert!(Instant::now() < deadline, "the pictures of the eight windows");
        koemawm.turn(&mut shell);
        screen.frame(&mut koemawm.state, false);
        thread::sleep(Duration::from_millis(5));
    }
    let popups = koemawm.bar_popups(&shell);
    assert_eq!(popups.len(), 1);
    assert!(
        popups[0].loc.x >= 0 && popups[0].loc.x + popups[0].size.w <= size.0,
        "within its monitor: {:?}",
        popups[0]
    );

    windows[0].lock_session(&mut koemawm, &mut shell);
    assert!(koemawm.state.is_locked());
    let mut settle = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        let wait = Instant::now() + Duration::from_millis(800);
        while Instant::now() < wait {
            koemawm.turn(shell);
            screen.frame(&mut koemawm.state, false);
            thread::sleep(Duration::from_millis(5));
        }
    };
    settle(&mut koemawm, &mut shell);
    assert_eq!(
        koemawm.bar_menus(&shell),
        0,
        "the preview goes at the lock screen"
    );
    let (taken, asked) = (koemawm.state.thumbnails_taken, koemawm.state.thumbnails_asked);
    settle(&mut koemawm, &mut shell);
    assert_eq!(
        koemawm.state.thumbnails_taken, taken,
        "no picture under the lock screen"
    );
    assert_eq!(
        koemawm.state.thumbnails_asked, asked,
        "and none asked for any more"
    );
}

/// `shell.toml` puts the Menu Iniciar button, the alternador and the apps at
/// the left or at the centre, and makes the bar small, medium or large, with no restart; the
/// room koemaWM keeps for the bar follows its height, and the Menu Iniciar opens over its button.
#[test]
fn the_bar_takes_the_alignment_and_the_size_of_shell_toml_with_no_restart() {
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir("alinhamento");
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    let seen = Seen::start("shell-alinhamento");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let config = runtime_dir.join("config/koema");
    let start = || {
        let bar = seen.screen().window("Barra de Tarefas do monitor headless-1");
        let button = bar.find("button", "Menu Iniciar")?;
        // the button is made anew when the alignment changes
        let (x, _, width, _) = seen.place(button)?;
        Some((x, width))
    };

    for (name, height) in [("small", 40), ("large", 60), ("medium", 48)] {
        for alignment in ["left", "center"] {
            let toml = format!("taskbar_size = \"{name}\"\ntaskbar_alignment = \"{alignment}\"\n");
            std::fs::write(config.join("shell.toml"), toml).unwrap();
            let what = format!("the bar {name} and at the {alignment}");
            let (x, width) = koemawm.run_until(&mut shell, &what, |k, s| {
                let bar = k.bars(s).pop()??;
                let wanted = Rectangle::new((0, size.1 - height).into(), (size.0, height).into());
                let usable = smithay::desktop::layer_map_for_output(&output).non_exclusive_zone();
                let (x, width) = start()?;
                let at_the_left = x < 8;
                // at the centre with the alternador and no app: the button left of the middle
                let at_the_centre = (size.0 / 2 - 120..size.0 / 2).contains(&x);
                let placed = if alignment == "left" {
                    at_the_left
                } else {
                    at_the_centre
                };
                (bar.geometry == wanted && usable.size.h == size.1 - height && placed).then_some((x, width))
            });

            // the Menu Iniciar opens over its button, inside the monitor, right above the bar
            let on_it = (f64::from(x + width / 2), f64::from(size.1 - height / 2));
            koemawm.press_and_release(on_it);
            let panel = koemawm.run_until(&mut shell, "the Menu Iniciar", |k, s| {
                k.panel_with_the_keyboard(s)
            });
            let Rectangle {
                loc,
                size: panel_size,
            } = panel.geometry;
            assert_eq!(
                loc.y + panel_size.h,
                size.1 - height,
                "{what}: right above the bar"
            );
            let over = (x + width / 2 - panel_size.w / 2).max(0);
            assert!(
                (loc.x - over).abs() <= 1,
                "{what}: over its button, {loc:?} for {over}"
            );
            koemawm.type_key(KEY_ESC);
            koemawm.run_until(&mut shell, "the Menu Iniciar closed", |k, s| k.no_panel(s, None));
        }
    }
}

/// The strip at the right end of the bar shows the desktop of its monitor
/// and, pressed again, brings the windows back; it is named for what a press does.
#[test]
fn the_strip_at_the_edge_of_the_bar_shows_the_desktop_and_brings_the_windows_back() {
    let runtime_dir = runtime_dir("show-desktop");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-show-desktop");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let _app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    let (seen, shown) = (&seen, &seen);
    let named = |name: &'static str| {
        move |_: &Koemawm, _: &ShellSupervisor| shown.screen().find("button", name).cloned()
    };
    koemawm.run_until(
        &mut shell,
        "the strip, named",
        named("Mostrar a área de trabalho"),
    );

    // the last column of pixels of the screen: the pointer thrown at the corner hits it
    let corner = (f64::from(size.0 - 1), f64::from(size.1 - 1));
    koemawm.click_until(&mut shell, corner, "the window minimised", |k| {
        k.state.is_minimized(&window)
    });
    assert_eq!(koemawm.state.focused_window(), None);
    koemawm.run_until(&mut shell, "the strip renamed", named("Devolver as janelas"));
    assert!(
        seen.screen()
            .find("button", "Mostrar a área de trabalho")
            .is_none()
    );

    koemawm.click_until(&mut shell, corner, "the window back, with the keyboard", |k| {
        !k.state.is_minimized(&window) && k.state.focused_window().as_ref() == Some(&window)
    });
    koemawm.run_until(
        &mut shell,
        "the strip named as at first",
        named("Mostrar a área de trabalho"),
    );
}

/// The Ajustes rápidos, opened by the bar's button, with the volume: the
/// button that mutes, the slider moved with the keyboard, another program's change, and Esc.
#[test]
fn the_ajustes_rapidos_open_from_the_bar_and_their_volume_follows_and_changes_the_server() {
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    const KEY_LEFT: u32 = 105;
    let runtime_dir = runtime_dir("ajustes-volume");
    let Some(sound) = private_sound::Sound::start("runtime-ajustes-volume", &["a"]) else {
        return;
    };
    let volume = |sink: &str| sound.pactl(&["get-sink-volume", sink]);
    let muted = |sink: &str| sound.pactl(&["get-sink-mute", sink]).contains("yes");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
    let seen = Seen::start("shell-ajustes-volume");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    sound.pactl(&["set-sink-volume", "a", "90%"]);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");

    let button = koemawm.run_until(&mut shell, "the bar's button", |_, _| {
        seen.screen().find("button", "Ajustes rápidos").cloned()
    });
    seen.click(&button);
    koemawm.run_until(&mut shell, "the Painel, with the volume", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (painel().find("slider", "Volume").is_some() && painel().says("90%")).then_some(())
    });

    // the button that mutes, named by what it does
    let mute = painel()
        .find("button", "Silenciar")
        .cloned()
        .expect("the button that mutes");
    seen.click(&mute);
    koemawm.run_until(&mut shell, "muted on the server", |_, _| muted("a").then_some(()));
    let unmute = koemawm.run_until(&mut shell, "the button renamed", |_, _| {
        painel().find("button", "Ativar o som").cloned()
    });
    seen.click(&unmute);
    koemawm.run_until(&mut shell, "unmuted on the server", |_, _| {
        (!muted("a")).then_some(())
    });

    // the slider, reached with Tab and moved with the arrow, 5% a press
    let deadline = Instant::now() + TIMEOUT;
    while !painel()
        .find("slider", "Volume")
        .is_some_and(|slider| slider.focused)
    {
        assert!(Instant::now() < deadline, "Tab reaches the slider");
        koemawm.type_key(KEY_TAB);
        koemawm.idle(&mut shell);
    }
    koemawm.type_key(KEY_LEFT);
    koemawm.run_until(&mut shell, "85% on the server", |_, _| {
        volume("a").contains(" 85% ").then_some(())
    });
    koemawm.run_until(&mut shell, "85% in the Painel", |_, _| {
        painel().says("85%").then_some(())
    });
    // the Ilha's Widget goes along
    koemawm.run_until(&mut shell, "85% on the Ilha", |_, _| {
        let bar = island_window(&seen.screen(), "main", "headless-1");
        (bar.find("button", "Volume"))
            .filter(|button| seen.description(button) == "Volume: 85%")
            .cloned()
    });

    // the pointer: where the slider is on screen, inside the Painel's padding of 12
    let panel = koemawm
        .panel_with_the_keyboard(&shell)
        .expect("the Painel")
        .geometry;
    let slider = painel().find("slider", "Volume").cloned().expect("the slider");
    let (x, y, width, height) = seen.extents(&slider);
    let along = |part: f64| {
        (
            f64::from(panel.loc.x + 12 + x) + f64::from(width) * part,
            f64::from(panel.loc.y + 12 + y + height / 2),
        )
    };
    let percent = || {
        let said = volume("a");
        let end = said.find('%').expect("a volume in percent");
        said[..end].rsplit(' ').next().unwrap().parse::<u32>().unwrap()
    };
    // a notch of the wheel over it is one step of 5%, as on the Ilha
    {
        use smithay::{
            backend::input::{Axis, AxisSource},
            input::pointer::AxisFrame,
        };
        let time = koemawm.time();
        koemawm.state.pointer_motion(along(0.5).into(), time);
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, 15.0)
            .v120(Axis::Vertical, 120);
        koemawm.state.pointer_axis(frame);
    }
    koemawm.run_until(&mut shell, "a step of 5% by the wheel", |_, _| {
        (percent().abs_diff(85) == 5).then_some(())
    });
    // pressed at three tenths, dragged to the middle and let go there
    let time = koemawm.time();
    koemawm.state.pointer_motion(along(0.3).into(), time);
    koemawm.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
    koemawm.run_until(&mut shell, "the press moves it there", |_, _| {
        (25..=35).contains(&percent()).then_some(())
    });
    for part in [0.35, 0.4, 0.45, 0.5] {
        let time = koemawm.time();
        koemawm.state.pointer_motion(along(part).into(), time);
        koemawm.idle(&mut shell);
    }
    let time = koemawm.time();
    koemawm
        .state
        .pointer_button(BTN_LEFT, ButtonState::Released, time);
    let dragged = koemawm.run_until(&mut shell, "dragged to the middle", |_, _| {
        Some(percent()).filter(|percent| (45..=55).contains(percent))
    });
    koemawm.run_until(&mut shell, "the Painel says what the server has", |_, _| {
        (painel().says(&format!("{dragged}%")) && percent() == dragged).then_some(())
    });

    // another program's change
    sound.pactl(&["set-sink-volume", "a", "40%"]);
    koemawm.run_until(&mut shell, "40% in the Painel", |_, _| {
        painel().says("40%").then_some(())
    });
    koemawm.idle(&mut shell);
    assert!(volume("a").contains(" 40% "), "showing it asks for nothing");

    // a click of the pointer on the button closes it, and another opens it
    let (x, y, width, height) = seen.extents(&button);
    let at = (f64::from(x + width / 2), f64::from(720 - 48 + y + height / 2));
    koemawm.press_and_release(at);
    koemawm.run_until(&mut shell, "closed by its button", |k, s| k.no_panel(s, None));
    koemawm.press_and_release(at);
    koemawm.run_until(&mut shell, "open again", |k, s| k.panel_with_the_keyboard(s));
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "closed by Esc", |k, s| k.no_panel(s, None));
}

/// A Painel opened from a Widget of the Ilha shows below it, centred on it,
/// on the Widget's monitor, with koemaWM told where it opens from; the two bars share the one
/// Painel; the count of Notificações opens the calendar Painel with the Histórico.
#[test]
fn a_painel_opens_below_the_ilhas_widget_and_the_bars_share_the_one_painel() {
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir("painel-da-ilha");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"quick_settings\", \"notifications\"]\n",
    );
    let bus = Bus::start("with-koemawm-painel-da-ilha");
    let probe = bus.connect();
    let mut koemawm = Koemawm::new();
    let (left, right) = ((1280, 720), (1024, 768));
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", right);
    let seen = Seen::start("shell-painel-da-ilha");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bars, and the shell answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    // a Notificação, for the count to show, and its Aviso gone
    notify(&bus, "uma", 500, 1);
    koemawm.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
    koemawm.run_until(&mut shell, "its Aviso gone", |k, _| k.avisos_when(0));
    let ilha = |monitor: &str| island_window(&seen.screen(), "main", monitor);
    let widget = |monitor: &str, name: &str| ilha(monitor).find("button", name).cloned();
    let quick = koemawm.run_until(&mut shell, "the Ilha's two Widgets", |_, _| {
        widget("headless-2", "Notificações")?;
        widget("headless-2", "Ajustes rápidos")
    });
    let bars = koemawm.run_until(&mut shell, "a bar of the Ilha on each monitor", |k, s| {
        k.islands(s, 1)
    });
    let bar = bars[1][0].geometry;
    let below = bar.loc.y + bar.size.h + 8;

    // the Ajustes rápidos, from the second monitor's Ilha
    seen.click(&quick);
    let origin = koemawm.run_until(&mut shell, "the Painel's first buffer", |k, s| {
        k.origin_when_shown(s)
    });
    let panel = koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    assert_eq!(
        (panel.monitor, panel.geometry.loc.y),
        (1, below),
        "below its bar: {panel:?}"
    );
    let (x, _, width, _) = seen.extents(&quick);
    let centre = |rect: Rectangle<i32, Logical>| rect.loc.x + rect.size.w / 2;
    let widget_centre = bar.loc.x + x + width / 2;
    assert!(
        (centre(panel.geometry) - widget_centre).abs() <= 16
            || panel.geometry.loc.x + panel.geometry.size.w == right.0,
        "centred on its widget, or at the monitor's edge: {:?} for {widget_centre}",
        panel.geometry
    );
    assert!(panel.geometry.loc.x >= 0 && panel.geometry.loc.x + panel.geometry.size.w <= right.0);
    // koemaWM was told the widget's place, on its bar, before the Painel showed
    let origin = origin.expect("the widget's place");
    let on_screen = Rectangle::new((left.0 + bar.loc.x, bar.loc.y).into(), bar.size);
    assert!(on_screen.contains_rect(origin), "{origin:?} in {on_screen:?}");
    assert!(
        seen.screen()
            .window("Ajustes rápidos do monitor headless-2")
            .says("Nenhuma saída de som")
    );

    // the Barra de Tarefas' button takes the one Painel, above it
    let taskbar = seen.screen().window("Barra de Tarefas do monitor headless-1");
    let button = taskbar
        .find("button", "Ajustes rápidos")
        .cloned()
        .expect("the bar's button");
    seen.click(&button);
    let panel = koemawm.run_until(&mut shell, "the one Painel, on the first monitor", |k, s| {
        k.panel_with_the_keyboard(s).filter(|panel| panel.monitor == 0)
    });
    assert_eq!(
        panel.geometry.loc.y + panel.geometry.size.h,
        left.1 - 48,
        "above the bar"
    );

    // the count opens the calendar Painel with the Histórico, below the Ilha, taking it back:
    // a click of the pointer, whose press closes the other Painel and whose release opens this
    let count = widget("headless-1", "Notificações").expect("the count");
    let top = bars[0][0].geometry;
    let (x, y, width, height) = seen.extents(&count);
    let on_count = (
        f64::from(top.loc.x + x + width / 2),
        f64::from(top.loc.y + y + height / 2),
    );
    koemawm.press_and_release(on_count);
    let panel = koemawm.run_until(&mut shell, "the calendar Painel below the Ilha", |k, s| {
        k.panel_with_the_keyboard(s)
            .filter(|panel| panel.geometry.loc.y == top.loc.y + top.size.h + 8)
    });
    assert_eq!(panel.monitor, 0);
    koemawm.run_until(&mut shell, "the Histórico in it", |_, _| {
        let painel = seen.screen().window("Calendário do monitor headless-1");
        (painel.says("uma") && painel.find("button", "Hoje").is_some()).then_some(())
    });
    // a click on its own widget closes it; opened again, Esc does
    seen.click(&count);
    koemawm.run_until(&mut shell, "closed by its widget", |k, s| k.no_panel(s, None));
    seen.click(&count);
    koemawm.run_until(&mut shell, "open again", |k, s| k.panel_with_the_keyboard(s));
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "closed by Esc", |k, s| k.no_panel(s, None));
    // and a press elsewhere on the Ilha does
    seen.click(&count);
    koemawm.run_until(&mut shell, "open once more", |k, s| k.panel_with_the_keyboard(s));
    koemawm.press_and_release((f64::from(top.loc.x + 3), f64::from(top.loc.y + top.size.h / 2)));
    koemawm.run_until(&mut shell, "closed by a press on the Ilha", |k, s| {
        k.no_panel(s, None)
    });

    // the Histórico emptied from the Painel: the count, which opened it, hides; the Painel
    // stays, and Esc still closes it
    seen.click(&count);
    koemawm.run_until(&mut shell, "open for the last time", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    let painel = || seen.screen().window("Calendário do monitor headless-1");
    seen.click(
        painel()
            .find("button", "Limpar")
            .expect("the button that empties it"),
    );
    koemawm.run_until(&mut shell, "the count hidden", |_, _| {
        widget("headless-1", "Notificações").is_none().then_some(())
    });
    koemawm.idle(&mut shell);
    assert!(
        koemawm.panel_with_the_keyboard(&shell).is_some(),
        "the Painel stays"
    );
    assert!(painel().says("Nenhuma notificação"));
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "closed by Esc, its widget gone", |k, s| {
        k.no_panel(s, None)
    });
}

/// With no system bus, as in every other test here, the Bluetooth's row is
/// dimmed and says that the service is not running; so does the Ilha's Widget, which still
/// opens the Ajustes rápidos.
#[test]
fn without_a_system_bus_the_bluetooth_is_dimmed_and_says_the_service_is_not_running() {
    let runtime_dir = runtime_dir("bluetooth-none");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"bluetooth\"]\n",
    );
    let seen = Seen::start("shell-bluetooth-none");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let absent = "O serviço de Bluetooth não está rodando";
    let widget = koemawm.run_until(&mut shell, "the Ilha's Widget", |_, _| {
        let bar = island_window(&seen.screen(), "main", "headless-1");
        bar.find("button", "Bluetooth").cloned()
    });
    assert_eq!(seen.description(&widget), format!("Bluetooth: {absent}"));
    seen.click(&widget);
    koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = seen.screen().window("Ajustes rápidos do monitor headless-1");
    assert!(painel.says(absent), "{}", painel.dump());
    let switch = painel.find("switch", "Bluetooth").expect("the switch");
    assert!(!switch.sensitive && !switch.chosen);
    assert_eq!(seen.description(switch), absent, "a screen reader is told why");
    // The Wi-Fi's row the same
    let no_network = "O serviço de rede não está rodando";
    assert!(painel.says(no_network), "{}", painel.dump());
    let wifi = painel.find("switch", "Wi-Fi").expect("the Wi-Fi's switch");
    assert!(!wifi.sensitive && !wifi.chosen);
    assert_eq!(seen.description(wifi), no_network);
}

/// The Bluetooth of the Ajustes rápidos against a fake BlueZ on the test's
/// own system bus: the switch and the paired devices follow BlueZ, a click connects and
/// disconnects, a device being tried says so, an error is shown in BlueZ's words as plain text,
/// the Painel keeps its place as the list comes and goes, and BlueZ leaving and coming back is
/// followed with the Painel open. The Ilha's Widget goes along.
#[test]
fn the_bluetooth_of_the_ajustes_rapidos_follows_bluez_and_connects_a_device() {
    use private_bluez::{Bluez, Connect, device};
    let runtime_dir = runtime_dir("bluetooth");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"bluetooth\"]\n",
    );
    let system = Bus::system(&runtime_dir);
    let devices = vec![
        device("<b>Fone</b>", "audio-headset", true, false),
        device("Teclado", "input-keyboard", true, true),
        device("De passagem", "phone", false, false),
    ];
    let bluez = Bluez::start(&system.address, Some("on"), devices);
    let seen = Seen::start("shell-bluetooth");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let on_the_ilha = |says: &str| {
        (island_window(&seen.screen(), "main", "headless-1"))
            .find("button", "Bluetooth")
            .filter(|button| seen.description(button) == says)
            .cloned()
    };
    let widget = koemawm.run_until(&mut shell, "the Ilha's Widget, connected", |_, _| {
        on_the_ilha("Bluetooth: Conectado a Teclado")
    });
    let bars = koemawm.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let below = bars[0][0].geometry.loc.y + bars[0][0].geometry.size.h + 8;

    // opened from the Ilha's Widget: the switch on, the paired devices by name
    seen.click(&widget);
    let open = koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    assert_eq!(open.geometry.loc.y, below);
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let device_button = |name: &str| painel().find("button", name).cloned();
    let switch = || painel().find("switch", "Bluetooth").cloned().expect("the switch");
    assert!(switch().chosen && switch().sensitive, "{}", painel().dump());
    // a name is the device's own words: shown as they are, never as markup
    let fone = device_button("<b>Fone</b>").expect("the device, by its name as plain text");
    let teclado = device_button("Teclado").expect("the other device");
    assert_eq!(seen.description(&teclado), "Conectado");
    assert!(device_button("De passagem").is_none(), "not paired, not listed");

    // a device that takes its time says so and takes no click; then it connects
    bluez.script.lock().unwrap().connect = Connect::Waits;
    seen.click(&fone);
    koemawm.run_until(&mut shell, "trying", |_, _| {
        device_button("<b>Fone</b>")
            .filter(|button| seen.description(button) == "Conectando…" && !button.sensitive)
    });
    bluez.script.lock().unwrap().connect = Connect::Works;
    koemawm.run_until(&mut shell, "connected", |_, _| {
        device_button("<b>Fone</b>")
            .filter(|button| seen.description(button) == "Conectado" && button.sensitive)
    });
    assert!(bluez.connected(1));
    koemawm.run_until(&mut shell, "two on the Ilha", |_, _| {
        on_the_ilha("Bluetooth: 2 aparelhos conectados")
    });
    // a click on one connected disconnects it
    seen.click(&fone);
    koemawm.run_until(&mut shell, "disconnected", |_, _| {
        (!bluez.connected(1))
            .then(|| device_button("<b>Fone</b>").filter(|b| seen.description(b).is_empty()))?
    });
    // refused: in plain words, not BlueZ's, with the device's name as plain text
    bluez.script.lock().unwrap().connect = Connect::Fails("<i>fora de alcance</i>");
    seen.click(&fone);
    koemawm.run_until(&mut shell, "the error", |_, _| {
        let said = "Não foi possível conectar a <b>Fone</b>. Deixe-o ligado e perto, e tente de novo.";
        (painel().says(said) && !painel().says("fora de alcance")).then_some(())
    });
    bluez.script.lock().unwrap().connect = Connect::Works;

    // turned off: BlueZ is asked, the devices go and the Painel stays right below the Ilha
    seen.click(&switch());
    let off = koemawm.run_until(&mut shell, "off, without the devices", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (!bluez.powered()
            && painel().says("Desligado")
            && device_button("Teclado").is_none()
            && panel.geometry.size.h < open.geometry.size.h)
            .then_some(panel)
    });
    assert_eq!(off.geometry.loc.y, below);
    assert!(
        !painel().says("fora de alcance"),
        "the error went with what was asked next"
    );
    koemawm.run_until(&mut shell, "off on the Ilha", |_, _| {
        on_the_ilha("Bluetooth: Desligado")
    });

    // from the Barra de Tarefas: turned on, the list comes and the Painel grows upward
    let taskbar = seen.screen().window("Barra de Tarefas do monitor headless-1");
    seen.click(
        taskbar
            .find("button", "Ajustes rápidos")
            .expect("the bar's button"),
    );
    let above = size.1 - 48;
    let short = koemawm.run_until(&mut shell, "the Painel above the bar", |k, s| {
        k.panel_with_the_keyboard(s)
            .filter(|panel| panel.geometry.loc.y + panel.geometry.size.h == above)
    });
    seen.click(&switch());
    let tall = koemawm.run_until(&mut shell, "on, with the devices", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (bluez.powered()
            && device_button("Teclado").is_some()
            && panel.geometry.size.h > short.geometry.size.h)
            .then_some(panel)
    });
    assert_eq!(
        tall.geometry.loc.y + tall.geometry.size.h,
        above,
        "still right above the bar"
    );
    assert!(tall.geometry.loc.y >= 0);

    // BlueZ goes with the Painel open: dimmed, saying so; and comes back: followed again
    let absent = "O serviço de Bluetooth não está rodando";
    bluez.service.quit();
    koemawm.run_until(&mut shell, "the service gone", |_, _| {
        (painel().says(absent) && !switch().sensitive && device_button("Teclado").is_none()).then_some(())
    });
    assert!(
        koemawm.panel_with_the_keyboard(&shell).is_some(),
        "the Painel stays"
    );
    let again = Bluez::start(
        &system.address,
        Some("off"),
        vec![device("Mouse", "input-mouse", true, false)],
    );
    koemawm.run_until(&mut shell, "the service back, off", |_, _| {
        (painel().says("Desligado") && switch().sensitive && !switch().chosen).then_some(())
    });
    seen.click(&switch());
    let mouse = koemawm.run_until(&mut shell, "on again, with its device", |_, _| {
        device_button("Mouse")
    });
    seen.click(&mouse);
    koemawm.run_until(&mut shell, "and answering", |_, _| {
        again.connected(1).then_some(())
    });
    koemawm.run_until(&mut shell, "the Ilha goes along", |_, _| {
        on_the_ilha("Bluetooth: Conectado a Mouse")
    });
}

/// The Wi-Fi of the Ajustes rápidos against a fake NetworkManager on the
/// test's own system bus: opening the Painel asks one search of networks; the networks show
/// once each, with many of them the Painel stays on the monitor; a click connects and leaves,
/// connecting says so, a failure is shown; what would ask an administrator's password is
/// dimmed and says why; the switch switches; NetworkManager leaving and coming back is followed
/// with the Painel open. The Ilha's Widget goes along.
#[test]
fn the_wifi_of_the_ajustes_rapidos_follows_networkmanager_and_connects_a_network() {
    use private_nm::{Connect, Nm, ap};
    let runtime_dir = runtime_dir("wifi");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"network\"]\n");
    let system = Bus::system(&runtime_dir);
    let mut aps = vec![ap(b"Casa", 70, true), ap(b"<b>Mercado</b>", 60, false)];
    // a street full of networks
    let many: Vec<String> = (0..40).map(|n| format!("Rede {n:02}")).collect();
    aps.extend(many.iter().map(|name| ap(name.as_bytes(), 35, true)));
    let nm = Nm::start(&system.address, Some(true), false, aps, &[(b"Casa", true)]);
    let calls = |method: &str| {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(&format!(" {method}")))
            .count()
    };
    let seen = Seen::start("shell-wifi");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let on_the_ilha = |says: &str| {
        (island_window(&seen.screen(), "main", "headless-1"))
            .find("button", "Rede")
            .filter(|button| seen.description(button) == says)
            .cloned()
    };
    let widget = koemawm.run_until(&mut shell, "the Ilha's Widget", |_, _| {
        on_the_ilha("Wi-Fi: sem conexão")
    });
    let bars = koemawm.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
    let below = bars[0][0].geometry.loc.y + bars[0][0].geometry.size.h + 8;
    assert_eq!(calls("RequestScan"), 0, "no search before the Painel opens");

    // opened: one search asked, the networks listed, and the Painel on the monitor
    seen.click(&widget);
    let open = koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    assert_eq!(open.geometry.loc.y, below);
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let network = |name: &str| painel().find("button", name).cloned();
    let switch = || painel().find("switch", "Wi-Fi").cloned().expect("the switch");
    let casa = koemawm.run_until(&mut shell, "the networks, free to click", |_, _| {
        network("Casa").filter(|button| button.sensitive)
    });
    koemawm.run_until(&mut shell, "one search asked", |_, _| {
        (calls("RequestScan") == 1).then_some(())
    });
    assert!(switch().chosen && switch().sensitive, "{}", painel().dump());
    assert_eq!(seen.description(&casa), "com senha");
    // a name is bytes from the air: shown as they are, never as markup
    let mercado = network("<b>Mercado</b>").expect("the network, by its name as plain text");
    assert_eq!(seen.description(&mercado), "");
    assert!(
        network("Rede 39").is_some(),
        "all of them are there, in a list that scrolls"
    );
    let tall = koemawm
        .panel_with_the_keyboard(&shell)
        .expect("the Painel")
        .geometry;
    assert!(
        tall.loc.y == below && tall.loc.y + tall.size.h <= size.1 - 48,
        "on the monitor: {tall:?}"
    );

    // a click connects: connecting for a while, then connected
    nm.script.lock().unwrap().connect = Connect::Waits;
    seen.click(&casa);
    koemawm.run_until(&mut shell, "connecting", |_, _| {
        network("Casa").filter(|button| seen.description(button) == "Conectando…. com senha")
    });
    assert!(painel().says("Conectando a Casa…"));
    nm.script.lock().unwrap().connect = Connect::Works;
    koemawm.run_until(&mut shell, "connected", |_, _| {
        network("Casa").filter(|button| seen.description(button) == "Conectada. com senha")
    });
    koemawm.run_until(&mut shell, "the Ilha goes along", |_, _| {
        on_the_ilha("Wi-Fi: Casa")
    });
    // a click on the one in use leaves it
    seen.click(&casa);
    koemawm.run_until(&mut shell, "left", |_, _| on_the_ilha("Wi-Fi: sem conexão"));
    assert_eq!(calls("Disconnect"), 1);
    // one that fails says so
    nm.script.lock().unwrap().connect = Connect::Fails;
    seen.click(&casa);
    koemawm.run_until(&mut shell, "the failure", |_, _| {
        painel().says("Não foi possível conectar a Casa").then_some(())
    });
    nm.script.lock().unwrap().connect = Connect::Works;

    // what would ask an administrator's password is dimmed and says why
    let needs_password = "Esta ação pede a senha de administrador";
    nm.permissions_change(Some("auth"));
    koemawm.run_until(&mut shell, "dimmed", |_, _| {
        let switch = switch();
        (!switch.sensitive && seen.description(&switch) == needs_password).then_some(())
    });
    let dimmed = network("Casa").expect("still listed");
    assert!(!dimmed.sensitive);
    assert_eq!(seen.description(&dimmed), format!("com senha. {needs_password}"));
    nm.permissions_change(Some("yes"));
    koemawm.run_until(&mut shell, "free again", |_, _| switch().sensitive.then_some(()));

    // switched off: NetworkManager is asked, the networks go and the Painel shrinks in place
    seen.click(&switch());
    let off = koemawm.run_until(&mut shell, "off, without the networks", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (!nm.wifi_enabled()
            && painel().says("Desligado")
            && network("Casa").is_none()
            && panel.geometry.size.h < tall.size.h)
            .then_some(panel)
    });
    assert_eq!(off.geometry.loc.y, below);
    koemawm.run_until(&mut shell, "off on the Ilha", |_, _| {
        on_the_ilha("Wi-Fi desligado")
    });
    assert_eq!(calls("RequestScan"), 1);

    // NetworkManager goes with the Painel open: dimmed, saying so; and comes back, on a cable
    let absent = "O serviço de rede não está rodando";
    nm.service.quit();
    koemawm.run_until(&mut shell, "the service gone", |_, _| {
        (painel().says(absent) && !switch().sensitive).then_some(())
    });
    assert!(
        koemawm.panel_with_the_keyboard(&shell).is_some(),
        "the Painel stays"
    );
    let _again = Nm::start(&system.address, None, true, vec![], &[]);
    koemawm.run_until(&mut shell, "the service back, on a cable", |_, _| {
        painel()
            .says("Rede cabeada em uso. Nenhum aparelho de Wi-Fi")
            .then_some(())
    });
    koemawm.run_until(&mut shell, "the cable on the Ilha", |_, _| {
        on_the_ilha("Rede cabeada")
    });
}

/// A new network with a password, joined from the row with the keyboard.
/// A click opens the field with the keyboard on it; what cannot be a password is not sent;
/// what is typed is hidden from a screen reader until asked to show; Esc closes the field and
/// leaves the Painel; a wrong password says so and leaves nothing saved, the field opening
/// empty again; the right one connects, sent as typed; the field goes with its network.
#[test]
fn a_new_wifi_network_is_joined_by_typing_its_password_in_the_row() {
    use private_nm::{Nm, ap};
    let runtime_dir = runtime_dir("wifi-password");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"network\"]\n");
    let system = Bus::system(&runtime_dir);
    let aps = vec![
        ap(b"Nova", 90, true),
        ap(b"Mercado", 30, false),
        ap(b"Some", 60, true),
    ];
    let nm = Nm::start(&system.address, Some(true), false, aps, &[]);
    nm.script.lock().unwrap().password = "senhacerta";
    let calls = |method: &str| {
        (nm.service.calls().iter())
            .filter(|call| call.ends_with(&format!(" {method}")))
            .count()
    };
    let seen = Seen::start("shell-wifi-password");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let widget = koemawm.run_until(&mut shell, "the Ilha's Widget", |_, _| {
        (island_window(&seen.screen(), "main", "headless-1"))
            .find("button", "Rede")
            .filter(|button| seen.description(button) == "Wi-Fi: sem conexão")
            .cloned()
    });
    seen.click(&widget);
    koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let network = |name: &str| painel().find("button", name).cloned();
    let button = |name: &str| painel().find("button", name).cloned().expect("the button");
    // the entry is named as the line above it
    let entry = |of: &str| {
        let name = format!("Senha de {of}");
        (painel().nodes().iter())
            .find(|node| node.name == name && node.role != "label")
            .cloned()
    };
    // nothing a screen reader is told says `word`
    let never_said = |word: &str| {
        let painel = painel();
        assert!(!painel.dump().contains(word), "{}", painel.dump());
        for node in painel.nodes() {
            assert!(!seen.description(node).contains(word), "{node:?}");
        }
    };
    let nova = koemawm.run_until(&mut shell, "the network, free to click", |_, _| {
        network("Nova").filter(|button| button.sensitive)
    });

    // a click asks the password, with the keyboard on the field, and sends nothing
    seen.click(&nova);
    let field = koemawm.run_until(&mut shell, "the field, with the keyboard", |_, _| {
        entry("Nova").filter(|entry| entry.focused)
    });
    assert!(!button("Conectar").sensitive, "nothing typed yet");
    // dimmed, it says the rule
    assert_eq!(
        seen.description(&button("Conectar")),
        "A senha tem de 8 a 63 caracteres"
    );
    // too short to be a password: Enter sends nothing
    koemawm.type_text("curta");
    koemawm.run_until(&mut shell, "five letters typed, hidden", |_, _| {
        (seen.text(&field).chars().count() == 5).then_some(())
    });
    assert_ne!(seen.text(&field), "curta");
    never_said("curta");
    koemawm.type_key(28); // Enter
    // shown when asked: this is what the reader would say, were it not hidden
    let reveal = painel().find("toggle button", "Mostrar a senha").cloned();
    let reveal = reveal.unwrap_or_else(|| panic!("the toggle: {}", painel().dump()));
    seen.click(&reveal);
    koemawm.run_until(&mut shell, "shown", |_, _| {
        (seen.text(&field) == "curta").then_some(())
    });
    seen.click(&reveal);
    koemawm.run_until(&mut shell, "hidden again", |_, _| {
        (seen.text(&field) != "curta").then_some(())
    });
    assert!(!button("Conectar").sensitive);
    assert_eq!(calls("AddAndActivateConnection"), 0);

    // Esc: the field goes, the Painel stays, the keyboard back on the network
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the field gone, the Painel there", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (entry("Nova").is_none() && network("Nova")?.focused).then_some(())
    });

    // a wrong password, by Enter: the row says so, nothing stays saved, the field opens empty
    seen.click(&nova);
    let field = koemawm.run_until(&mut shell, "the field again", |_, _| {
        entry("Nova").filter(|entry| entry.focused)
    });
    assert_eq!(seen.text(&field), "", "what was typed before is gone");
    koemawm.type_text("senhaerrada");
    koemawm.run_until(&mut shell, "typed", |_, _| {
        button("Conectar").sensitive.then_some(())
    });
    koemawm.type_key(28);
    koemawm.type_key(28);
    koemawm.run_until(&mut shell, "the password did not serve", |_, _| {
        (painel().says("A senha de Nova não serviu") && entry("Nova").is_none() && nm.saved() == 0)
            .then_some(())
    });
    assert_eq!(calls("AddAndActivateConnection"), 1);
    never_said("senhaerrada");

    // the right one, by Conectar: connected, with exactly what was typed
    koemawm.run_until(&mut shell, "free to try again", |_, _| {
        network("Nova").filter(|button| button.sensitive && seen.description(button) == "com senha")
    });
    seen.click(&nova);
    let field = koemawm.run_until(&mut shell, "the field, empty", |_, _| {
        entry("Nova").filter(|entry| entry.focused)
    });
    assert_eq!(seen.text(&field), "");
    koemawm.type_text("senhacerta");
    koemawm.run_until(&mut shell, "typed", |_, _| {
        button("Conectar").sensitive.then_some(())
    });
    never_said("senhacerta");
    seen.click(&button("Conectar"));
    koemawm.run_until(&mut shell, "connected", |_, _| {
        network("Nova").filter(|button| seen.description(button) == "Conectada. com senha")
    });
    assert!(entry("Nova").is_none());
    let sent = nm.added().last().unwrap().print(false).to_string();
    assert!(
        sent.contains("'psk': <'senhacerta'>"),
        "what was typed, and nothing else"
    );
    never_said("senhacerta");

    // a field whose network goes out of range goes with it
    let other = network("Some").expect("the other network");
    seen.click(&other);
    koemawm.run_until(&mut shell, "the other's field", |_, _| {
        entry("Some").filter(|entry| entry.focused)
    });
    koemawm.type_text("qualquer");
    nm.remove_ap(3);
    koemawm.run_until(&mut shell, "gone with its network", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (entry("Some").is_none() && network("Some").is_none()).then_some(())
    });
    // with no field, Esc closes the Painel
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| {
        k.panel_with_the_keyboard(s).is_none().then_some(())
    });
}

/// The power menu at the foot of the Ajustes rápidos, against a fake logind
/// on the test's own system bus, which records what it is asked and does nothing. Suspending
/// is asked at the click, once and without interaction; restarting, powering off and quitting
/// ask first, in a line below the buttons, with the keyboard on Cancelar, so that neither a
/// second click nor Enter held confirms; Esc and Cancelar give up; Confirmar asks once; a
/// refusal shows; without logind the whole row is dimmed; quitting asks koemaWM.
#[test]
fn the_power_menu_suspends_at_once_and_asks_before_the_rest() {
    use private_logind::Logind;
    let runtime_dir = runtime_dir("power-menu");
    pin(&runtime_dir, &[]);
    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    let seen = Seen::start("shell-power-menu");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let opens = koemawm.run_until(&mut shell, "the button of the Ajustes rápidos", |_, _| {
        seen.screen().find("button", "Ajustes rápidos").cloned()
    });
    seen.click(&opens);
    koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let button = |name: &str| painel().find("button", name).cloned();
    let the = |name: &str| button(name).unwrap_or_else(|| panic!("{name}: {}", painel().dump()));
    let asked = |text: &str| painel().says(text);
    let acted = || logind.acted();
    let all = ["Suspender", "Reiniciar", "Desligar", "Sair"];
    // longer than a double click lasts (GTK's default is 400 ms)
    let after_a_double_click = |koemawm: &mut Koemawm, shell: &mut _| {
        let since = std::time::Instant::now();
        koemawm.run_until(shell, "a double click's time", |_, _| {
            (since.elapsed() > Duration::from_millis(600)).then_some(())
        });
    };
    koemawm.run_until(&mut shell, "logind's answers: all free", |_, _| {
        all.iter()
            .all(|name| button(name).is_some_and(|button| button.sensitive))
            .then_some(())
    });
    assert!(acted().is_empty(), "nothing is asked for by opening the Painel");
    // locking is koemaWM's, and this one says nothing would answer: there, dimmed, saying why
    let lock = the("Bloquear");
    assert!(!lock.sensitive);
    assert_eq!(
        seen.description(&lock),
        "O bloqueio de tela não está disponível nesta sessão"
    );

    // suspending: at the click, once though clicked twice, without interaction
    seen.click(&the("Suspender"));
    seen.click(&the("Suspender"));
    koemawm.run_until(&mut shell, "suspended", |_, _| (acted().len() == 1).then_some(()));
    koemawm.idle(&mut shell);
    assert_eq!(acted(), [("Suspend".to_owned(), false)]);
    assert!(!asked("Suspender agora?"));

    // powering off asks first: nothing called, the keyboard on Cancelar, no button for a click
    let off = the("Desligar");
    seen.click(&off);
    koemawm.run_until(&mut shell, "the question, the keyboard on Cancelar", |_, _| {
        (asked("Desligar agora?") && button("Cancelar")?.focused).then_some(())
    });
    for name in all {
        assert!(
            !the(name).sensitive,
            "{name} takes no click while the question stands"
        );
    }
    // Confirmar is not where the click was: after Desligar, a second click of a double click
    // lands on nothing (after Sair it may land on Confirmar, which is deaf then: see below)
    let (x, y, w, h) = seen.extents(&the("Confirmar"));
    let (ox, oy, ow, oh) = seen.extents(&off);
    assert!(
        x >= ox + ow || ox >= x + w || y >= oy + oh || oy >= y + h,
        "Confirmar at {:?}, the button clicked at {:?}",
        (x, y, w, h),
        (ox, oy, ow, oh)
    );
    // Enter, as from a key held down, is on Cancelar: the question goes, nothing was asked
    koemawm.type_key(28);
    koemawm.run_until(&mut shell, "given up, the keyboard back on the button", |_, _| {
        (!asked("Desligar agora?") && button("Desligar")?.focused).then_some(())
    });
    koemawm.type_key(28);
    koemawm.run_until(&mut shell, "asked again by Enter on the button", |_, _| {
        (asked("Desligar agora?") && button("Cancelar")?.focused).then_some(())
    });
    // Esc gives up too, and the Painel stays
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "given up by Esc, the Painel there", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (!asked("Desligar agora?") && button("Desligar")?.sensitive).then_some(())
    });
    assert_eq!(acted().len(), 1, "nothing asked of logind by asking the user");

    // Confirmar: asked of logind, once
    seen.click(&the("Desligar"));
    koemawm.run_until(&mut shell, "the question", |_, _| {
        asked("Desligar agora?").then_some(())
    });
    after_a_double_click(&mut koemawm, &mut shell);
    seen.click(&the("Confirmar"));
    koemawm.run_until(&mut shell, "powered off, the question gone", |_, _| {
        (acted().len() == 2 && !asked("Desligar agora?")).then_some(())
    });
    koemawm.idle(&mut shell);
    assert_eq!(acted()[1..], [("PowerOff".to_owned(), false)]);

    // refused though it was free: the row says so, in logind's words
    logind.script.lock().unwrap().refused = Some("Operation inhibited");
    seen.click(&the("Reiniciar"));
    koemawm.run_until(&mut shell, "the question", |_, _| {
        asked("Reiniciar agora?").then_some(())
    });
    after_a_double_click(&mut koemawm, &mut shell);
    seen.click(&the("Confirmar"));
    koemawm.run_until(&mut shell, "the refusal", |_, _| {
        asked("Operation inhibited").then_some(())
    });
    assert_eq!(acted()[2..], [("Reboot".to_owned(), false)]);
    logind.script.lock().unwrap().refused = None;

    // logind goes while a question stands: the question goes, the whole row is dimmed
    seen.click(&the("Reiniciar"));
    koemawm.run_until(&mut shell, "the question", |_, _| {
        asked("Reiniciar agora?").then_some(())
    });
    logind.service.quit();
    koemawm.run_until(&mut shell, "without logind", |_, _| {
        (asked("O serviço de sessão (logind) não está rodando")
            && !asked("Reiniciar agora?")
            && all
                .iter()
                .all(|name| button(name).is_some_and(|button| !button.sensitive)))
        .then_some(())
    });
    let again = Logind::start(&system.address);
    koemawm.run_until(&mut shell, "logind back: free again", |_, _| {
        all.iter()
            .all(|name| button(name).is_some_and(|button| button.sensitive))
            .then_some(())
    });

    // what is free is asked anew each time the Painel opens: another user logged in meanwhile
    again.script.lock().unwrap().can_reboot = "challenge";
    // and koemaWM now runs the program that starts the lock screen
    let locks = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = locks.clone();
    koemawm
        .state
        .set_lock_request(Some(Box::new(move || counted.set(counted.get() + 1))));
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    seen.click(&opens);
    koemawm.run_until(&mut shell, "the Painel again", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koemawm.run_until(
        &mut shell,
        "restarting would ask a password: dimmed, saying so",
        |_, _| {
            let restart = button("Reiniciar")?;
            (!restart.sensitive && seen.description(&restart) == "Esta ação pede a senha de administrador")
                .then_some(())
        },
    );
    assert!(the("Desligar").sensitive && the("Sair").sensitive);

    // locking: at the click, with no question, asked of koemaWM and not of logind
    assert_eq!(locks.get(), 0, "nothing is asked for by opening the Painel");
    seen.click(&the("Bloquear"));
    koemawm.run_until(&mut shell, "koemaWM asked to lock", |_, _| {
        (locks.get() == 1).then_some(())
    });
    koemawm.idle(&mut shell);
    assert_eq!(locks.get(), 1);
    assert!(!asked("Bloquear agora?") && again.acted().is_empty());

    // quitting asks first, then asks koemaWM
    let clicked = std::time::Instant::now();
    seen.click(&the("Sair"));
    koemawm.run_until(&mut shell, "the question", |_, _| {
        asked("Sair agora?").then_some(())
    });
    assert!(!koemawm.state.quit_requested, "not before Confirmar");
    // seen by hand: over a bar at the bottom the Painel grows upwards, and Confirmar comes up
    // where Sair was clicked; the second click of a double click must not confirm
    seen.click(&the("Confirmar"));
    // the click is answered before it returns, and the question came up after `clicked`: one
    // answered this soon was within a double click's time (400 ms). On a machine too slow for
    // that there is nothing to see
    let early = clicked.elapsed() < Duration::from_millis(380);
    koemawm.idle(&mut shell);
    if early {
        assert!(
            !koemawm.state.quit_requested && asked("Sair agora?"),
            "Confirmar is deaf right after the question"
        );
    }
    if !koemawm.state.quit_requested {
        after_a_double_click(&mut koemawm, &mut shell);
        seen.click(&the("Confirmar"));
    }
    koemawm.run_until(&mut shell, "koemaWM asked to quit", |k, _| {
        k.state.quit_requested.then_some(())
    });
    assert!(again.acted().is_empty(), "quitting is not logind's");
}

/// The brightness of a screen the system dims, with a folder of backlights
/// of the test's own and a fake logind. Without such a screen there is no row; with one, the
/// slider asks logind for the kernel's step, never less than the floor; what changes outside
/// is followed with the Painel open; a refusal dims the row until the Painel opens again.
#[test]
fn the_brightness_row_is_there_with_a_backlight_and_asks_logind() {
    use private_logind::Logind;
    let runtime_dir = runtime_dir("brightness");
    pin(&runtime_dir, &[]);
    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    let backlights = runtime_dir.join("backlight");
    logind.script.lock().unwrap().backlights = Some(backlights.clone());
    let seen = Seen::start("shell-brightness");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let opens = koemawm.run_until(&mut shell, "the button of the Ajustes rápidos", |_, _| {
        seen.screen().find("button", "Ajustes rápidos").cloned()
    });
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let slider = || painel().find("slider", "Brilho").cloned();
    let dimmed = || logind.dimmed();

    // no screen the system dims: no row
    seen.click(&opens);
    let without = koemawm.run_until(&mut shell, "the Painel", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        painel().find("button", "Desligar").map(|_| panel)
    });
    assert!(slider().is_none(), "{}", painel().dump());
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));

    // a notebook's screen: the row is there when the Painel opens again, which grew to fit it
    let device = backlights.join("intel_backlight");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("type"), "raw\n").unwrap();
    std::fs::write(device.join("max_brightness"), "400\n").unwrap();
    std::fs::write(device.join("brightness"), "120\n").unwrap();
    seen.click(&opens);
    let with = koemawm.run_until(&mut shell, "the Painel, with the brightness", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        (slider()?.sensitive && painel().says("30%")).then_some(panel)
    });
    assert!(
        with.geometry.size.h > without.geometry.size.h,
        "the Painel grew by a row"
    );
    // above the bar at the bottom: it grows upwards, its foot where it was
    let foot = |panel: &Panel| panel.geometry.loc.y + panel.geometry.size.h;
    assert_eq!(foot(&with), foot(&without));
    assert!(dimmed().is_empty(), "nothing asked by opening");

    // the slider, reached with Tab: an arrow asks logind for the kernel's step
    let deadline = Instant::now() + TIMEOUT;
    while !slider().is_some_and(|slider| slider.focused) {
        assert!(Instant::now() < deadline, "Tab reaches the slider");
        koemawm.type_key(15); // Tab
        koemawm.idle(&mut shell);
    }
    koemawm.type_key(106); // the right arrow
    koemawm.run_until(&mut shell, "35%", |_, _| painel().says("35%").then_some(()));
    assert_eq!(
        dimmed(),
        [("backlight".to_owned(), "intel_backlight".to_owned(), 140)]
    );
    // Home: the floor, never 0
    koemawm.type_key(102);
    koemawm.run_until(&mut shell, "the floor", |_, _| painel().says("5%").then_some(()));
    assert_eq!(dimmed().last().unwrap().2, 20);
    // where the slider itself is, not only what the label says
    let at = || seen.value(&slider().expect("the slider"));
    assert_eq!(at(), 5.0);

    // the notebook's own keys: followed with the Painel open, and never written back
    let asked = dimmed().len();
    std::fs::write(device.join("brightness"), "200\n").unwrap();
    koemawm.run_until(&mut shell, "50%, read from outside", |_, _| {
        (painel().says("50%") && at() == 50.0).then_some(())
    });
    koemawm.idle(&mut shell);
    assert_eq!(dimmed().len(), asked);

    // another session in front: refused, the row dimmed with why, the value as it is
    logind.script.lock().unwrap().in_foreground = false;
    koemawm.type_key(106);
    koemawm.run_until(&mut shell, "refused: dimmed", |_, _| {
        (!slider()?.sensitive && painel().says("O sistema não deixou mudar o brilho desta tela"))
            .then_some(())
    });
    assert!(painel().says("50%"), "{}", painel().dump());
    koemawm.run_until(&mut shell, "the slider back where the screen is", |_, _| {
        (at() == 50.0).then_some(())
    });
    assert_eq!(
        std::fs::read_to_string(device.join("brightness")).unwrap(),
        "200\n"
    );
    // live again when the Painel opens anew
    logind.script.lock().unwrap().in_foreground = true;
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    seen.click(&opens);
    koemawm.run_until(&mut shell, "live again", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (slider()?.sensitive && painel().says("50%")).then_some(())
    });

    // the screen gone: no row the next time
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    std::fs::remove_dir_all(&device).unwrap();
    seen.click(&opens);
    let gone = koemawm.run_until(&mut shell, "the Painel, without the brightness", |k, s| {
        let panel = k.panel_with_the_keyboard(s)?;
        painel().find("button", "Desligar").map(|_| panel)
    });
    assert!(slider().is_none());
    assert_eq!(gone.geometry.size.h, without.geometry.size.h);
}

/// The brightness of external monitors, over the cable, with a fake
/// `ddcutil` of the test's own. Without the program there is no row; with it, a slider for each
/// monitor that answers, named when there is more than one brightness; a key writes the
/// monitor's step; of many keys while the slow program runs only the first and the last are
/// written, the Painel closes at once meanwhile, and the write that waited is still made.
#[test]
fn the_brightness_of_external_monitors_is_written_over_the_cable_the_last_value_only() {
    let runtime_dir = runtime_dir("ddc");
    pin(&runtime_dir, &[]);
    let ddc = runtime_dir.join("ddcutil");
    let block = |n: u32, bus: u32, connector: &str, model: &str| {
        format!(
            "Display {n}\n   I2C bus:          /dev/i2c-{bus}\n   DRM connector:    card1-{connector}\n   Monitor:          ACM:{model}:SN{n}\n\n"
        )
    };
    let writes = || -> Vec<String> {
        let calls = std::fs::read_to_string(ddc.join("calls")).unwrap_or_default();
        (calls
            .lines()
            .filter(|call| call.contains("setvcp"))
            .map(str::to_owned))
        .collect()
    };
    let seen = Seen::start("shell-ddc");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let opens = koemawm.run_until(&mut shell, "the button of the Ajustes rápidos", |_, _| {
        seen.screen().find("button", "Ajustes rápidos").cloned()
    });
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let sliders = || -> Vec<String> {
        let painel = painel();
        (painel
            .names("slider")
            .into_iter()
            .filter(|name| name.starts_with("Brilho"))
            .map(str::to_owned))
        .collect()
    };
    let slider = |name: &str| painel().find("slider", name).cloned();

    // the program is not installed: no row
    seen.click(&opens);
    koemawm.run_until(&mut shell, "the Painel", |k, s| {
        k.panel_with_the_keyboard(s)?;
        painel().find("button", "Desligar").map(|_| ())
    });
    koemawm.idle(&mut shell);
    assert_eq!(sliders(), Vec::<String>::new(), "{}", painel().dump());
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));

    // installed, with one monitor that answers: its row comes once it is read, unnamed
    std::fs::create_dir_all(&ddc).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_ddcutil.sh");
    std::os::unix::fs::symlink(&script, ddc.join("ddcutil")).unwrap();
    std::fs::write(ddc.join("detect"), block(1, 5, "DP-1", "Tela A")).unwrap();
    std::fs::write(ddc.join("bus-5"), "90\n").unwrap();
    seen.click(&opens);
    koemawm.run_until(&mut shell, "the monitor's brightness", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (sliders() == ["Brilho"] && seen.value(&slider("Brilho")?) == 90.0 && painel().says("90%"))
            .then_some(())
    });
    assert!(writes().is_empty(), "nothing is written by opening");

    // a key on the slider writes the monitor's step
    let deadline = Instant::now() + TIMEOUT;
    while !slider("Brilho").is_some_and(|slider| slider.focused) {
        assert!(Instant::now() < deadline, "Tab reaches the slider");
        koemawm.type_key(15); // Tab
        koemawm.idle(&mut shell);
    }
    koemawm.type_key(105); // the left arrow
    koemawm.run_until(&mut shell, "85 written", |_, _| {
        (std::fs::read_to_string(ddc.join("bus-5")).ok()? == "85\n" && painel().says("85%")).then_some(())
    });
    assert_eq!(writes(), ["--bus 5 --noverify setvcp 10 85"]);

    // the program is slow, and the key is pressed ten times: the first is written, and of the
    // rest only the last; the Painel closes at once meanwhile, and the last is still written
    std::fs::write(ddc.join("sleep"), "1.5\n").unwrap();
    for _ in 0..10 {
        koemawm.type_key(105);
    }
    koemawm.run_until(&mut shell, "where the finger is, at once", |_, _| {
        painel().says("35%").then_some(())
    });
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    assert_ne!(
        std::fs::read_to_string(ddc.join("bus-5")).unwrap(),
        "35\n",
        "closed before the last write"
    );
    koemawm.run_until(&mut shell, "the last one written all the same", |_, _| {
        (std::fs::read_to_string(ddc.join("bus-5")).ok()? == "35\n").then_some(())
    });
    assert_eq!(
        writes()[1..],
        [
            "--bus 5 --noverify setvcp 10 80",
            "--bus 5 --noverify setvcp 10 35"
        ]
    );
    std::fs::remove_file(ddc.join("sleep")).unwrap();

    // a second monitor, and a notebook's screen: each brightness is named apart
    std::fs::write(
        ddc.join("detect"),
        block(1, 5, "DP-1", "Tela A") + &block(2, 12, "DP-3", "Tela B"),
    )
    .unwrap();
    std::fs::write(ddc.join("bus-12"), "40\n").unwrap();
    std::fs::write(ddc.join("max-12"), "255\n").unwrap();
    let device = runtime_dir.join("backlight/intel_backlight");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("max_brightness"), "400\n").unwrap();
    std::fs::write(device.join("brightness"), "120\n").unwrap();
    seen.click(&opens);
    koemawm.run_until(&mut shell, "the three of them", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (sliders() == ["Brilho", "Brilho de Tela A", "Brilho de Tela B"]).then_some(())
    });
    assert_eq!(seen.value(&slider("Brilho").unwrap()), 30.0, "the notebook's own");
    assert_eq!(seen.value(&slider("Brilho de Tela A").unwrap()), 35.0);
    // 40 of 255
    assert_eq!(seen.value(&slider("Brilho de Tela B").unwrap()), 16.0);
    assert!(painel().says("Tela A") && painel().says("Tela B"));
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));

    // one stops answering, the notebook's screen goes: the one left is unnamed again
    std::fs::remove_file(ddc.join("bus-5")).unwrap();
    std::fs::remove_dir_all(&device).unwrap();
    seen.click(&opens);
    koemawm.run_until(&mut shell, "the one that answers", |k, s| {
        k.panel_with_the_keyboard(s)?;
        (sliders() == ["Brilho"] && seen.value(&slider("Brilho")?) == 16.0).then_some(())
    });
    koemawm.type_key(1);
    koemawm.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));

    // the program gone: no row
    std::fs::remove_file(ddc.join("ddcutil")).unwrap();
    seen.click(&opens);
    koemawm.run_until(&mut shell, "no brightness at all", |k, s| {
        k.panel_with_the_keyboard(s)?;
        sliders().is_empty().then_some(())
    });
}

/// Without a sound server the volume's row is dimmed and says so.
#[test]
fn without_a_sound_server_the_ajustes_rapidos_say_there_is_no_output() {
    let runtime_dir = runtime_dir("ajustes-no-sound");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-ajustes-no-sound");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let button = koemawm.run_until(&mut shell, "the bar's button", |_, _| {
        seen.screen().find("button", "Ajustes rápidos").cloned()
    });
    seen.click(&button);
    koemawm.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let painel = seen.screen().window("Ajustes rápidos do monitor headless-1");
    assert!(painel.says("Nenhuma saída de som"), "{}", painel.dump());
    assert!(painel.find("slider", "Volume").is_none());
    assert!(painel.all("button").iter().all(|button| !button.sensitive));
}

/// With no sound server at all, the Ilha's volume stays, dimmed, saying
/// there is no output, and the shell stays up.
#[test]
fn without_a_sound_server_the_ilhas_volume_is_dimmed_and_the_shell_stays_up() {
    let runtime_dir = runtime_dir("ilha-no-sound");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
    let seen = Seen::start("shell-ilha-no-sound");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let none = "Nenhuma saída de som";
    let widget = || {
        (island_window(&seen.screen(), "main", "headless-1"))
            .find("button", "Volume")
            .filter(|button| seen.description(button) == none)
            .cloned()
    };
    let shown = koemawm.run_until(&mut shell, "no output on the Widget", |_, _| widget());
    let pid = shell.pid();
    assert!(!shown.sensitive, "dimmed, and the wheel and a click do nothing");
    // through the failed connection and its retries, a second apart
    for _ in 0..2 {
        koemawm.idle(&mut shell);
    }
    assert_eq!(shell.pid(), pid, "the shell stays up");
    assert!(widget().is_some());
}

/// The Ilha's volume drawn by the library's view from sample data, in a
/// program that is not the Koema Shell, with its tooltip.
#[test]
fn the_ilhas_volume_draws_sample_data_outside_the_shell() {
    let runtime_dir = runtime_dir("ilha-volume-preview");
    let seen = Seen::start("ilha-volume-preview");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let mut preview = started_as_the_shell(
        &runtime_dir,
        None,
        None,
        Some(&seen),
        &[
            "KOEMA_ISLAND_PREVIEW=1",
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "volume_preview",
        ],
    );
    koemawm.run_until(&mut preview, "the sample volume in the preview", |_, _| {
        let screen = seen.screen().window("Prévia do volume");
        let button = screen.find("button", "Volume")?;
        screen.says("40%").then_some(())?;
        (seen.description(button) == "Volume: 40%, mudo").then_some(())
    });
}

/// Not a test: what [`the_ilhas_volume_draws_sample_data_outside_the_shell`] starts, a GTK
/// program with the view and no data source.
#[test]
#[ignore]
fn volume_preview() {
    use gtk4::{self as gtk, prelude::*};
    use koema_shell::volume::{Output, shown};
    if std::env::var_os("KOEMA_ISLAND_PREVIEW").is_none() {
        return;
    }
    gtk::init().unwrap();
    let sample = Output {
        percent: 40,
        muted: true,
    };
    let window = gtk::Window::builder()
        .title("Prévia do volume")
        .child(&koema_shell::zones::island_volume(&shown(Some(&sample))))
        .build();
    window.present();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

// The Menu Iniciar and the calendar grow from the button that opened them
// and close back into it, as pictures koemaWM draws, their Vidro Líquido with them. koemaWM's
// clock is set by hand: every frame is drawn at an instant the test chooses.

/// A folder standing for `/usr/share` without its app files: the Menu Iniciar then lists only
/// the apps a test installs, the same on every machine.
fn system_data_without_apps(runtime_dir: &std::path::Path) -> PathBuf {
    let dir = runtime_dir.join("system-data");
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir("/usr/share").unwrap().flatten() {
        if entry.file_name() != "applications" {
            std::os::unix::fs::symlink(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    dir
}

/// The real shell with only the apps a test installs in its Menu Iniciar, drawing with GTK's
/// software renderer: its pictures are then the same whatever the video card.
fn shell_with_own_apps(runtime_dir: &std::path::Path) -> ShellSupervisor {
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(runtime_dir).display()
    );
    let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
    started_as_the_shell(runtime_dir, Some("cairo"), None, None, &command)
}

/// Installs, for the shell of `runtime_dir`, an app named `name` that writes the file it gives
/// when it is opened.
fn install_app(runtime_dir: &std::path::Path, app: &str, name: &str) -> PathBuf {
    let opened = runtime_dir.join(format!("opened-{app}"));
    let script = runtime_dir.join(format!("{app}.sh"));
    executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", opened.display()));
    let files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&files).unwrap();
    let file = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}\"\n",
        script.display()
    );
    std::fs::write(files.join(format!("org.koemaos.{app}.desktop")), file).unwrap();
    opened
}

/// A papel de parede of `size` in 16 px black and white squares, whose straight edges show
/// where the Desfoque is, for the shell of `runtime_dir`.
fn squares_wallpaper(runtime_dir: &std::path::Path, size: (i32, i32)) {
    let rgba: Vec<u8> = (0..size.1)
        .flat_map(|y| (0..size.0).map(move |x| if (x / 16 + y / 16) % 2 == 0 { 255 } else { 0 }))
        .flat_map(|v| [v, v, v, 255])
        .collect();
    let image = runtime_dir.join("quadrados.png");
    camera::save(&image, size, &rgba);
    std::fs::write(
        runtime_dir.join("config/koema/appearance.toml"),
        format!(
            "color_scheme = \"dark\"\n\n[wallpaper]\nimage = \"{}\"\n",
            image.display()
        ),
    )
    .unwrap();
}

/// The built-in dark Tema with its text and the apps' icons transparent, for the shell of
/// `runtime_dir`: what is left is drawn the same whatever the machine's fonts and icons.
fn dark_tema_without_text(runtime_dir: &std::path::Path) {
    let (_, _, css, symbol) = pictures::glass::TEMAS[0];
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(config.join("themes")).unwrap();
    let css = pictures::glass::without_text(css, symbol) + "\n.start-menu-app image { opacity: 0; }\n";
    std::fs::write(config.join("themes/sem-texto.css"), css).unwrap();
    // without the alternador de Áreas de Trabalho, as the references were drawn
    let shell = "theme = \"sem-texto.css\"\nworkspace_switcher = false\n";
    std::fs::write(config.join("shell.toml"), shell).unwrap();
}

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// `r` grown by `by` on each side.
fn grown(r: Rectangle<i32, Logical>, by: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (r.loc.x - by, r.loc.y - by).into(),
        (r.size.w + 2 * by, r.size.h + 2 * by).into(),
    )
}

/// Of `part` of two pictures of a monitor `width` wide, how many pixels differ, and how many
/// there are; only those inside `within` and outside `except`.
fn differing(
    a: &[u8],
    b: &[u8],
    width: i32,
    within: Rectangle<i32, Logical>,
    except: Option<Rectangle<i32, Logical>>,
) -> (usize, usize) {
    let (mut differ, mut all) = (0, 0);
    for y in within.loc.y..within.loc.y + within.size.h {
        for x in within.loc.x..within.loc.x + within.size.w {
            if except.is_some_and(|e| e.contains((x, y))) {
                continue;
            }
            let at = ((y * width + x) * 4) as usize;
            all += 1;
            differ += usize::from(a[at..at + 4] != b[at..at + 4]);
        }
    }
    (differ, all)
}

/// Where the picture of `panel`, on a monitor at `monitor` on the screen, is `shown` of the way
/// from its button, on that monitor's pixels; and how opaque.
fn painel_picture(panel: &Panel, monitor: (i32, i32), shown: f64) -> (Rectangle<i32, Logical>, f64) {
    let monitor = smithay::utils::Point::<i32, Logical>::from(monitor);
    let place = Rectangle::new(panel.geometry.loc + monitor, panel.geometry.size).to_f64();
    let picture = animation::panel(place, panel.origin.expect("its button").to_f64(), shown);
    let rect = Rectangle::new(picture.rect.loc - monitor.to_f64(), picture.rect.size);
    (rect.to_i32_round(), picture.alpha)
}

/// The frame just drawn at the clock's instant on `screen`, a monitor of `size`: the same drawn
/// from scratch, and the Painel's Efeito de Fundo under the whole of its picture: above the bar,
/// under the picture most pixels differ from the same instant drawn without any Efeito de
/// Fundo, and beyond the picture and its shadow none does.
fn assert_glass_follows(
    koemawm: &mut Koemawm,
    screen: &mut camera::Screen,
    frame: &[u8],
    size: (i32, i32),
    (picture, alpha): (Rectangle<i32, Logical>, f64),
    what: &str,
) {
    let scratch = screen.frame(&mut koemawm.state, true);
    let whole = Rectangle::from_size(size.into());
    let (differ, _) = differing(frame, &scratch, size.0, whole, None);
    let most = (frame.iter().zip(&scratch)).map(|(a, b)| a.abs_diff(*b)).max();
    // where the damage cuts a shrunk picture in two, each piece's texture coordinates are
    // interpolated on their own: a few columns sampled one step apart (34 pixels when seen),
    // never a part missing or left behind
    assert!(
        most <= Some(1) && differ <= 64,
        "{what}: {differ} pixels, by up to {most:?}, unlike the same instant drawn from scratch"
    );
    let without = screen.without_effects(&mut koemawm.state);
    let above_bar = Rectangle::from_size((size.0, size.1 - 48).into());
    let (beyond, _) = differing(frame, &without, size.0, above_bar, Some(grown(picture, 17)));
    assert_eq!(
        beyond, 0,
        "{what}: nothing of the glass beyond {picture:?} and its shadow"
    );
    if alpha > 0.1 {
        let under = grown(picture, -3).intersection(above_bar).unwrap_or_default();
        let (differ, all) = differing(frame, &without, size.0, under, None);
        assert!(
            differ * 10 >= all * 7,
            "{what}: the glass under {picture:?} at {alpha:.2}: {differ} of {all} pixels"
        );
    }
}

/// The frames of `screen` at `times` ms after `start`, each checked with
/// [`assert_glass_follows`] for the picture of `panel`, `opening` or closing.
fn painel_frames(
    koemawm: &mut Koemawm,
    screen: &mut camera::Screen,
    panel: &Panel,
    monitor: (i32, i32),
    size: (i32, i32),
    (start, opening): (Duration, bool),
    times: &[u64],
) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    for &t in times {
        koemawm.state.clock = animation::Clock::Fixed(start + ms(t));
        let frame = screen.frame(&mut koemawm.state, false);
        let way = t as f64 / animation::PANEL.as_millis() as f64;
        let shown = if opening { way } else { 1.0 - way };
        let picture = painel_picture(panel, monitor, shown.clamp(0.0, 1.0));
        let what = format!("{} {t} ms", if opening { "opening" } else { "closing" });
        assert_glass_follows(koemawm, screen, &frame, size, picture, &what);
        frames.push(frame);
    }
    frames
}

/// Of a monitor `width` wide, `part`.
fn crop(image: &[u8], width: i32, part: Rectangle<i32, Logical>) -> Vec<u8> {
    (part.loc.y..part.loc.y + part.size.h)
        .flat_map(|y| {
            let start = ((y * width + part.loc.x) * 4) as usize;
            image[start..start + (part.size.w * 4) as usize].to_vec()
        })
        .collect()
}

#[test]
fn the_menu_iniciar_grows_from_its_button_with_its_glass_and_closes_back_into_it() {
    const KEY_ESC: u32 = 1;
    const KEY_ENTER: u32 = 28;
    const SIZE: (i32, i32) = (1280, 720);
    let runtime_dir = runtime_dir("painel-animado");
    pin(&runtime_dir, &[]);
    squares_wallpaper(&runtime_dir, SIZE);
    install_app(&runtime_dir, "Arquivos", "Arquivos");
    install_app(&runtime_dir, "Navegador", "Navegador");
    let opened = install_app(&runtime_dir, "Beta", "Qoema Beta");
    // the reference compares koemaWM's drawing, not this machine's fonts
    dark_tema_without_text(&runtime_dir);
    let mut koemawm = Koemawm::new();
    koemawm.state.quality = koema_config::koemawm::Level::High;
    let output = koemawm.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    koemawm.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koemawm.idle(&mut shell);
    let start = (f64::from(SIZE.0) / 2.0 - 12.0, f64::from(SIZE.1) - 24.0);
    let mut screen = camera::Screen::new(&output);
    let shown_at = Duration::from_secs(1000);
    koemawm.state.clock = animation::Clock::Fixed(shown_at);
    let before = screen.frame(&mut koemawm.state, false);

    koemawm.press_and_release(start);
    let panel = koemawm.run_until(&mut shell, "the Menu's first buffer", |k, s| {
        k.origin_when_shown(s)?;
        k.panels(s).pop()
    });
    assert!(panel.keyboard, "the keyboard is the Menu's at its first buffer");
    assert!(
        panel.glass.is_some() && panel.blur.is_some(),
        "and so is its glass: {panel:?}"
    );
    // nothing more from the shell until the frames are drawn: they show its first buffer
    let times = [0, 17, 33, 50, 67, 83, 100, 133, 167, 200];
    let opening = painel_frames(
        &mut koemawm,
        &mut screen,
        &panel,
        (0, 0),
        SIZE,
        (shown_at, true),
        &times,
    );
    let place = grown(panel.geometry, 17)
        .intersection(Rectangle::from_size(SIZE.into()))
        .unwrap();
    // the bar's button shows the click: above the bar only
    let above_bar = place
        .intersection(Rectangle::from_size((SIZE.0, SIZE.1 - 48).into()))
        .unwrap();
    let before_place = crop(&before, SIZE.0, above_bar);
    let first = crop(&opening[0], SIZE.0, above_bar);
    assert!(
        first == before_place,
        "at the first frame it is still transparent in its button"
    );
    for pair in opening.windows(2) {
        assert!(pair[0] != pair[1], "each frame changes");
    }
    let (middle, _) = painel_picture(&panel, (0, 0), 0.5);
    let centre = |r: Rectangle<i32, Logical>| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
    let (from, to, at) = (
        centre(panel.origin.unwrap()),
        centre(panel.geometry),
        centre(middle),
    );
    let between = |a: i32, b: i32, x: i32| a.min(b) <= x && x <= a.max(b);
    assert!(
        middle.size.w < panel.geometry.size.w && between(from.0, to.0, at.0) && between(from.1, to.1, at.1),
        "at 100 ms smaller than at rest, between the button and its place: {middle:?}"
    );
    reference::assert_matches_reference(
        "menu-iniciar-abrindo-meio",
        (place.size.w as u32, place.size.h as u32),
        &crop(&opening[6], SIZE.0, place),
    );
    assert_eq!(koemawm.state.animating_panels(), 1);
    koemawm.turn(&mut shell);
    assert_eq!(koemawm.state.animating_panels(), 0, "over at 200 ms");

    // at rest, drawn: what its closing picture is made of
    koemawm.state.clock = animation::Clock::Fixed(shown_at + ms(1000));
    koemawm.idle(&mut shell);
    let at_rest = screen.frame(&mut koemawm.state, false);
    let hidden_at = shown_at + ms(2000);
    koemawm.state.clock = animation::Clock::Fixed(hidden_at);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes it", |k, s| k.no_panel(s, None));
    let closing = painel_frames(
        &mut koemawm,
        &mut screen,
        &panel,
        (0, 0),
        SIZE,
        (hidden_at, false),
        &[0, 17, 50, 100, 150, 183],
    );
    let first = crop(&closing[0], SIZE.0, panel.geometry);
    assert!(
        first == crop(&at_rest, SIZE.0, panel.geometry),
        "it starts as it was"
    );
    koemawm.state.clock = animation::Clock::Fixed(hidden_at + ms(200));
    let gone = screen.frame(&mut koemawm.state, false);
    assert!(crop(&gone, SIZE.0, above_bar) == before_place, "gone at 200 ms");
    koemawm.turn(&mut shell);
    assert_eq!(koemawm.state.animating_panels(), 0, "and forgotten");

    // opened again while it closes, it grows back from where it got to, and the keyboard is
    // the Menu's while it does
    let hidden_at = hidden_at + ms(1000);
    koemawm.press_and_release(start);
    koemawm.run_until(&mut shell, "open again", |k, s| k.panel_with_the_keyboard(s));
    koemawm.state.clock = animation::Clock::Fixed(hidden_at - ms(500));
    koemawm.idle(&mut shell);
    screen.frame(&mut koemawm.state, false);
    koemawm.state.clock = animation::Clock::Fixed(hidden_at);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "closed again", |k, s| k.no_panel(s, None));
    painel_frames(
        &mut koemawm,
        &mut screen,
        &panel,
        (0, 0),
        SIZE,
        (hidden_at, false),
        &[17, 50],
    );
    koemawm.press_and_release(start);
    let again = koemawm.run_until(&mut shell, "opened mid-close", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(again.geometry, panel.geometry);
    assert_eq!(koemawm.state.animating_panels(), 1, "the closing one taken over");
    // from 75% of the way at 50 ms, the rest in a quarter of the time
    let frame = screen.frame(&mut koemawm.state, false);
    let picture = painel_picture(&again, (0, 0), 0.75);
    assert_glass_follows(&mut koemawm, &mut screen, &frame, SIZE, picture, "turned around");
    koemawm.state.clock = animation::Clock::Fixed(hidden_at + ms(60));
    koemawm.type_text("qoema");
    koemawm.type_key(KEY_ENTER);
    let frame = screen.frame(&mut koemawm.state, false);
    let picture = painel_picture(&again, (0, 0), 0.75 + 10.0 / 200.0);
    assert_glass_follows(
        &mut koemawm,
        &mut screen,
        &frame,
        SIZE,
        picture,
        "typed while growing",
    );
    koemawm.run_until(&mut shell, "the app typed opened", |_, _| {
        opened.exists().then_some(())
    });

    save_strips("menu-iniciar", &[&opening, &closing], SIZE.0, place);
}

/// With `KOEMA_KEY_FRAMES=<folder>`, saves `strips`, frames of a monitor `width` wide, as rows
/// of `part` side by side, one row per strip, as `<name>.png` there.
fn save_strips(name: &str, strips: &[&[Vec<u8>]], width: i32, part: Rectangle<i32, Logical>) {
    let Some(dir) = std::env::var_os("KOEMA_KEY_FRAMES") else {
        return;
    };
    let columns = strips.iter().map(|s| s.len()).max().unwrap_or(0) as i32;
    let mut rgba = Vec::new();
    for strip in strips {
        for y in 0..part.size.h {
            for column in 0..columns {
                let row = Rectangle::new((part.loc.x, part.loc.y + y).into(), (part.size.w, 1).into());
                match strip.get(column as usize) {
                    Some(frame) => rgba.extend(crop(frame, width, row)),
                    None => rgba.extend(std::iter::repeat_n(0, (part.size.w * 4) as usize)),
                }
            }
        }
    }
    let size = (part.size.w * columns, part.size.h * strips.len() as i32);
    camera::save(
        &std::path::Path::new(&dir).join(format!("{name}.png")),
        size,
        &rgba,
    );
}

#[test]
fn with_two_monitors_the_menu_iniciar_grows_from_its_own_bars_button_also_opened_by_the_keyboard() {
    const ALT_S: &[u32] = &[56, 31];
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir("painel-animado-dois-monitores");
    pin(&runtime_dir, &[]);
    let (left, right) = ((1280, 720), (1024, 768));
    squares_wallpaper(&runtime_dir, (1280, 768));
    let mut koemawm = Koemawm::new();
    let left_output = koemawm.add_monitor("1", left);
    let right_output = koemawm.add_monitor("2", right);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koemawm.run_until(&mut shell, "a bar on each monitor", |k, s| k.bars_with_blur(s, 3));
    let _app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window, (100, 100), false);
    koemawm.idle(&mut shell);
    let mut screens = [
        camera::Screen::new(&left_output),
        camera::Screen::new(&right_output),
    ];
    let monitors = [((0, 0), left), ((left.0, 0), right)];
    let shown_at = Duration::from_secs(1000);

    for (opened_by, monitor) in [("Alt + S", 0), ("a click", 1)] {
        let shown_at = shown_at + ms(1000 * monitor as u64);
        koemawm.state.clock = animation::Clock::Fixed(shown_at);
        for screen in &mut screens {
            screen.frame(&mut koemawm.state, false);
        }
        // the pointer on the right monitor: the keyboard opens it on the active window's
        if monitor == 0 {
            let time = koemawm.time();
            koemawm
                .state
                .pointer_motion((f64::from(left.0 + 500), 300.0).into(), time);
            koemawm.chord(ALT_S);
        } else {
            koemawm.press_and_release((f64::from(left.0 + right.0 / 2) - 12.0, f64::from(right.1) - 24.0));
        }
        let panel = koemawm.run_until(&mut shell, opened_by, |k, s| {
            k.origin_when_shown(s)?;
            k.panels(s).pop()
        });
        assert_eq!(panel.monitor, monitor, "{opened_by}");
        let ((x, y), size) = monitors[monitor];
        let bar = Rectangle::new((x, size.1 - 48).into(), (size.0, 48).into());
        assert!(
            bar.contains_rect(panel.origin.unwrap()),
            "{opened_by}: its own bar's button"
        );
        painel_frames(
            &mut koemawm,
            &mut screens[monitor],
            &panel,
            (x, y),
            size,
            (shown_at, true),
            &[17, 33, 100],
        );
        koemawm.state.clock = animation::Clock::Fixed(shown_at + ms(500));
        koemawm.type_key(KEY_ESC);
        koemawm.run_until(&mut shell, "closed", |k, s| k.panels(s).is_empty().then_some(()));
    }
}

/// The key frames of the Menu Iniciar and of the calendar opening and closing, in both
/// built-in Temas over their own papel de parede, at the high quality level, saved as strips
/// with `KOEMA_KEY_FRAMES=<folder>`: `<painel>-<tema>.png`, the opening above the closing.
#[test]
#[ignore]
fn key_frames_of_the_painels_opening_and_closing_in_both_temas() {
    const KEY_ESC: u32 = 1;
    const SIZE: (i32, i32) = (1280, 720);
    if std::env::var_os("KOEMA_KEY_FRAMES").is_none() {
        return;
    }
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let temas = [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (tema, scheme, wallpaper) in temas {
        let runtime_dir = runtime_dir(&format!("quadros-paineis-{tema}"));
        pin(&runtime_dir, &[]);
        std::fs::write(
            runtime_dir.join("config/koema/appearance.toml"),
            format!(
                "color_scheme = \"{scheme}\"\n\n[wallpaper]\nimage = \"{}\"\n",
                wallpapers.join(wallpaper).display()
            ),
        )
        .unwrap();
        install_app(&runtime_dir, "Arquivos", "Arquivos");
        install_app(&runtime_dir, "Navegador", "Navegador");
        let mut koemawm = Koemawm::new();
        koemawm.state.quality = koema_config::koemawm::Level::High;
        let output = koemawm.add_monitor("1", SIZE);
        let mut shell = shell_with_own_apps(&runtime_dir);
        koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
        koemawm.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        koemawm.idle(&mut shell);
        let mut screen = camera::Screen::new(&output);
        let buttons = [
            (
                "menu-iniciar",
                (f64::from(SIZE.0) / 2.0 - 12.0, f64::from(SIZE.1) - 24.0),
            ),
            ("calendario", (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0)),
        ];
        for (n, (painel, button)) in buttons.into_iter().enumerate() {
            let shown_at = Duration::from_secs(1000 + 10 * n as u64);
            koemawm.state.clock = animation::Clock::Fixed(shown_at);
            screen.frame(&mut koemawm.state, false);
            koemawm.press_and_release(button);
            let panel = koemawm.run_until(&mut shell, painel, |k, s| {
                k.origin_when_shown(s)?;
                k.panels(s).pop()
            });
            let frame_at = |koemawm: &mut Koemawm, screen: &mut camera::Screen, at: Duration| {
                koemawm.state.clock = animation::Clock::Fixed(at);
                screen.frame(&mut koemawm.state, false)
            };
            let times = [0, 17, 33, 67, 100, 133, 167, 200];
            let opening: Vec<_> = times
                .iter()
                .map(|&t| frame_at(&mut koemawm, &mut screen, shown_at + ms(t)))
                .collect();
            koemawm.idle(&mut shell);
            frame_at(&mut koemawm, &mut screen, shown_at + ms(1000));
            let hidden_at = shown_at + ms(2000);
            koemawm.state.clock = animation::Clock::Fixed(hidden_at);
            koemawm.type_key(KEY_ESC);
            koemawm.run_until(&mut shell, "closed", |k, s| k.panels(s).is_empty().then_some(()));
            let closing: Vec<_> = times
                .iter()
                .map(|&t| frame_at(&mut koemawm, &mut screen, hidden_at + ms(t)))
                .collect();
            let place = grown(panel.geometry, 17).merge(panel.origin.unwrap());
            let place = place.intersection(Rectangle::from_size(SIZE.into())).unwrap();
            save_strips(&format!("{painel}-{tema}"), &[&opening, &closing], SIZE.0, place);
        }
    }
}

/// The lightness, 0 to 255, of each of `image`'s pixels in `part`: the mean of red, green and
/// blue.
fn lightness(image: &[u8], width: i32, part: Rectangle<i32, Logical>) -> Vec<f64> {
    crop(image, width, part)
        .chunks(4)
        .map(|p| (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0)
        .collect()
}

/// The Menu Iniciar and the calendar take the Tema switched to, light or dark, closed
/// or open, also when the user's `gtk-4.0/gtk.css` brings a dark GTK theme, as the window mode's
/// copy of the developer's does.
#[test]
fn the_painels_follow_the_tema_over_a_gtk_theme_the_users_gtk_css_brings() {
    const KEY_ESC: u32 = 1;
    const SIZE: (i32, i32) = (1280, 720);
    let runtime_dir = runtime_dir("paineis-tema-trocado");
    pin(&runtime_dir, &[]);
    install_app(&runtime_dir, "Arquivos", "Arquivos");
    // what a dark GTK theme gives the Painéis' widgets, at GTK's user priority
    let gtk = runtime_dir.join("config/gtk-4.0");
    std::fs::create_dir_all(&gtk).unwrap();
    std::fs::write(
        gtk.join("gtk.css"),
        "list, entry { background-color: rgb(36, 36, 36); color: rgb(222, 222, 222); }\n\
         calendar, calendar > header { color: rgb(222, 222, 222); }\n",
    )
    .unwrap();
    let shell_toml = runtime_dir.join("config/koema/shell.toml");
    // appearance.toml stays as it is, claro ou escuro dark: only `theme` of shell.toml changes
    let mut koemawm = Koemawm::new();
    let output = koemawm.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    koemawm.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koemawm.idle(&mut shell);
    let mut screen = camera::Screen::new(&output);
    let pictures = std::env::var_os("KOEMA_PICTURES").map(PathBuf::from);
    let painels = [
        (
            "menu-iniciar",
            (f64::from(SIZE.0) / 2.0 - 12.0, f64::from(SIZE.1) - 24.0),
        ),
        ("calendario", (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0)),
    ];
    let bar = Rectangle::new((0, SIZE.1 - 40).into(), (200, 30).into());
    let mean = |l: &[f64]| l.iter().sum::<f64>() / l.len() as f64;

    // the Painel open, drawn: its mean lightness, and how many pixels of its top strip (the
    // search field's text, the month and year) are dark and how many light
    let look =
        |koemawm: &mut Koemawm, shell: &ShellSupervisor, screen: &mut camera::Screen, picture: &str| {
            let panel = koemawm.panels(shell).pop().expect("a Painel open");
            let frame = screen.frame(&mut koemawm.state, false);
            if let Some(dir) = &pictures {
                camera::save(&dir.join(format!("{picture}.png")), SIZE, &frame);
            }
            let g = panel.geometry;
            let top = Rectangle::new((g.loc.x + 12, g.loc.y + 12).into(), (g.size.w - 24, 28).into());
            let top = lightness(&frame, SIZE.0, top);
            (
                mean(&lightness(&frame, SIZE.0, g)),
                top.iter().filter(|&&l| l < 100.0).count(),
                top.iter().filter(|&&l| l > 160.0).count(),
            )
        };
    let is_light = |(mean, dark, _): (f64, usize, usize)| mean > 128.0 && dark > 20;
    let is_dark = |(mean, _, light): (f64, usize, usize)| mean < 100.0 && light > 20;
    let open = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, button: (f64, f64)| {
        koemawm.press_and_release(button);
        koemawm.run_until(shell, "the Painel with its glass", |k, s| {
            k.panels(s).pop().filter(|panel| panel.glass.is_some())
        });
        koemawm.idle(shell);
    };
    let close = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        koemawm.type_key(KEY_ESC);
        koemawm.run_until(shell, "the Painel closed", |k, s| {
            k.panels(s).is_empty().then_some(())
        });
        koemawm.idle(shell);
    };
    // `theme` is written to shell.toml, and on until the bar is drawn in it
    let switch =
        |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, screen: &mut camera::Screen, tema: &str| {
            std::fs::write(&shell_toml, format!("theme = \"{tema}\"\n")).unwrap();
            let light = tema == "Koema Claro";
            let deadline = Instant::now() + TIMEOUT;
            while (mean(&lightness(&screen.frame(&mut koemawm.state, false), SIZE.0, bar)) > 128.0) != light {
                assert!(Instant::now() < deadline, "the bar drawn in {tema}");
                koemawm.turn(shell);
                thread::sleep(Duration::from_millis(5)); // pacing only
            }
            koemawm.idle(shell);
        };

    // as the owner did: each opened and closed in Koema Escuro first
    for (painel, button) in painels {
        open(&mut koemawm, &mut shell, button);
        let seen = look(&mut koemawm, &shell, &mut screen, &format!("escuro-{painel}"));
        assert!(is_dark(seen), "{painel} in Koema Escuro: {seen:?}");
        close(&mut koemawm, &mut shell);
    }
    switch(&mut koemawm, &mut shell, &mut screen, "Koema Claro");
    for (painel, button) in painels {
        open(&mut koemawm, &mut shell, button);
        let seen = look(&mut koemawm, &shell, &mut screen, &format!("claro-{painel}"));
        assert!(
            is_light(seen),
            "{painel} light with dark text after the switch to Koema Claro: {seen:?}"
        );
        close(&mut koemawm, &mut shell);
    }

    // one open while the Tema changes takes it at once, both ways
    let (_, calendar) = painels[1];
    open(&mut koemawm, &mut shell, calendar);
    switch(&mut koemawm, &mut shell, &mut screen, "Koema Escuro");
    let seen = look(&mut koemawm, &shell, &mut screen, "escuro-calendario-aberto");
    assert!(is_dark(seen), "the open calendar in Koema Escuro: {seen:?}");
    switch(&mut koemawm, &mut shell, &mut screen, "Koema Claro");
    let seen = look(&mut koemawm, &shell, &mut screen, "claro-calendario-aberto");
    assert!(is_light(seen), "the open calendar in Koema Claro: {seen:?}");
    close(&mut koemawm, &mut shell);

    // and back to Koema Escuro while they are closed
    switch(&mut koemawm, &mut shell, &mut screen, "Koema Escuro");
    for (painel, button) in painels {
        open(&mut koemawm, &mut shell, button);
        let seen = look(
            &mut koemawm,
            &shell,
            &mut screen,
            &format!("escuro-de-novo-{painel}"),
        );
        assert!(is_dark(seen), "{painel} back in Koema Escuro: {seen:?}");
        close(&mut koemawm, &mut shell);
    }
}

/// What koemaWM answers `request` with on its socket.
fn asked(koemawm: &mut Koemawm, request: &str) -> serde_json::Value {
    let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    assert!(reply["error"].is_null(), "{request}: {reply}");
    reply["ok"].clone()
}

/// The Ilha's three Widgets of the Tiling, read through the accessibility
/// tree, with the real Koema Shell. Each shows what koemaWM tells of the Área de Trabalho its
/// monitor shows and of the active window, and asks koemaWM for the change: the control's
/// buttons turn the Tiling, the monóculo and the floating on and off, and stay as koemaWM says
/// when it does not follow; the layout goes on with a click and with the wheel and back with a
/// right click, which leaves the focus where it was; the Pilha shows the window clicked.
#[test]
fn the_ilhas_widgets_of_the_tiling_follow_koemawm_and_change_it() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let runtime_dir = runtime_dir("ilha-tiling");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"layout\"\nleft = [\"tiling_layout\"]\n\n\
         [[bar]]\nname = \"main\"\nleft = [\"stack\", \"tiling_control\"]\n\n\
         [[bar]]\nname = \"float\"\nleft = [\"only_floating\"]\n\n\
         [widget.only_floating]\ntype = \"tiling_control\"\ntiling = false\nmonocle = false\n",
    );
    let seen = Seen::start("shell-ilha-tiling");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let bar = |name: &str| island_window(&seen.screen(), name, "headless-1");
    // a button of the control, once it is down or not, and to be pressed or not
    let button = |name: &str, down: bool, sensitive: bool| {
        (bar("main").find("toggle button", name))
            .filter(|button| button.chosen == down && button.sensitive == sensitive)
            .cloned()
    };
    let area = |koemawm: &mut Koemawm| asked(koemawm, r#"{"query":"workspaces"}"#)[0].clone();
    let window = |koemawm: &mut Koemawm, title: &str| {
        let windows = asked(koemawm, r#"{"query":"windows"}"#);
        let found = windows.as_array().unwrap().iter().find(|w| w["title"] == title);
        found
            .unwrap_or_else(|| panic!("no window {title}: {windows}"))
            .clone()
    };

    // an Área that floats: no layout, and of the control only the Tiling to be pressed
    let tiling = koemawm.run_until(&mut shell, "the control", |_, _| button("Tiling", false, true));
    assert!(
        button("Monóculo", false, false).is_some(),
        "{}",
        bar("main").dump()
    );
    assert!(
        button("Flutuante", false, false).is_some(),
        "{}",
        bar("main").dump()
    );
    assert!(bar("layout").all("button").is_empty(), "{}", bar("layout").dump());

    // the Tiling on: the layout shows, with its name in Portuguese
    seen.click(&tiling);
    koemawm.run_until(&mut shell, "the Tiling on", |_, _| button("Tiling", true, true));
    assert_eq!(area(&mut koemawm)["mode"], "tiling");
    let layout_named = |name: &str| bar("layout").find("button", name).cloned();
    let bsp = koemawm.run_until(&mut shell, "BSP on the Widget", |_, _| layout_named("BSP"));

    // the monóculo with no window: koemaWM does not follow, and the button stays as it was
    let monocle = koemawm.run_until(&mut shell, "the monóculo", |_, _| {
        button("Monóculo", false, true)
    });
    seen.click(&monocle);
    koemawm.idle(&mut shell);
    assert!(
        button("Monóculo", false, true).is_some(),
        "{}",
        bar("main").dump()
    );
    assert!(button("Flutuante", false, false).is_some(), "no active window");

    // a click goes to the next layout, in koemaWM
    seen.click(&bsp);
    koemawm.run_until(&mut shell, "Colunas on the Widget", |_, _| {
        layout_named("Colunas")
    });
    assert_eq!(area(&mut koemawm)["layout"], "columns");

    // two windows; the pointer over the layout: a right click goes back, a notch of the wheel
    // goes on and one the other way goes back, and the active window stays the active one
    let _one = TestWindow::open(&mut koemawm, &mut shell, "org.example.One", "Um");
    let _two = TestWindow::open(&mut koemawm, &mut shell, "org.example.Two", "Dois");
    koemawm.run_until(&mut shell, "Flutuante to be pressed", |_, _| {
        button("Flutuante", false, true)
    });
    assert_eq!(window(&mut koemawm, "Dois")["focused"], true);
    let bars = koemawm.run_until(&mut shell, "the bars", |k, s| k.islands(s, 3));
    let geometry = bars[0][0].geometry;
    let centre = geometry.loc.to_f64() + geometry.size.to_f64().downscale(2.0).to_point();
    koemawm.press_and_release_button(centre.into(), 0x111); // BTN_RIGHT
    koemawm.run_until(&mut shell, "BSP again", |_, _| layout_named("BSP"));
    assert_eq!(area(&mut koemawm)["layout"], "bsp");
    assert_eq!(window(&mut koemawm, "Dois")["focused"], true, "the focus stayed");
    let wheel = |koemawm: &mut Koemawm, v120: i32| {
        let time = koemawm.time();
        koemawm.state.pointer_motion(centre, time);
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, f64::from(v120) * 15.0 / 120.0)
            .v120(Axis::Vertical, v120);
        koemawm.state.pointer_axis(frame);
    };
    wheel(&mut koemawm, 120);
    koemawm.run_until(&mut shell, "Colunas by the wheel", |_, _| layout_named("Colunas"));
    wheel(&mut koemawm, -120);
    koemawm.run_until(&mut shell, "BSP by the wheel", |_, _| layout_named("BSP"));
    assert_eq!(area(&mut koemawm)["layout"], "bsp");

    // no Pilha yet; the two windows in one: an entry for each, in order, the one in sight down
    assert!(bar("main").find("toggle button", "Um").is_none());
    asked(&mut koemawm, r#"{"command":"stack-all"}"#);
    let entry = |title: &str, down: bool| {
        (bar("main").find("toggle button", title))
            .filter(|entry| entry.chosen == down)
            .cloned()
    };
    let hidden = koemawm.run_until(&mut shell, "the Pilha", |_, _| entry("Um", false));
    assert!(entry("Dois", true).is_some(), "{}", bar("main").dump());
    // its title is its name for the screen reader, and its tooltip
    // a click on the one hidden shows it, with the focus
    seen.click(&hidden);
    koemawm.run_until(&mut shell, "Um in sight", |_, _| {
        entry("Um", true).and(entry("Dois", false))
    });
    assert_eq!(window(&mut koemawm, "Um")["focused"], true);

    // a control with one button only, by its options; the pointer presses it twice with no
    // pause: the active window out of the layout and back, still the active one
    // the bar's tree may not be read yet: only the control's one button is to be there
    koemawm.run_until(&mut shell, "the float bar's one button", |_, _| {
        let bar = island_window(&seen.screen(), "float", "headless-1");
        (bar.names("toggle button") == ["Flutuante"]).then_some(())
    });
    let only = |down: bool| {
        (island_window(&seen.screen(), "float", "headless-1").find("toggle button", "Flutuante"))
            .filter(|button| button.chosen == down && button.sensitive)
            .cloned()
    };
    let bars = koemawm.run_until(&mut shell, "the bars", |k, s| k.islands(s, 3));
    let geometry = bars[0][2].geometry;
    let button_at = geometry.loc.to_f64() + geometry.size.to_f64().downscale(2.0).to_point();
    koemawm.press_and_release(button_at.into());
    koemawm.run_until(&mut shell, "floating by the pointer", |_, _| only(true));
    assert_eq!(window(&mut koemawm, "Um")["floating"], true);
    assert_eq!(window(&mut koemawm, "Um")["focused"], true, "the focus stayed");
    koemawm.press_and_release(button_at.into());
    koemawm.run_until(&mut shell, "back in the layout by the pointer", |_, _| {
        only(false)
    });
    assert_eq!(window(&mut koemawm, "Um")["floating"], false);
    assert_eq!(window(&mut koemawm, "Um")["focused"], true, "the focus stayed");

    // the same by the screen reader
    let floating = button("Flutuante", false, true).expect("Flutuante");
    seen.click(&floating);
    let floating = koemawm.run_until(&mut shell, "Flutuante on", |_, _| button("Flutuante", true, true));
    assert_eq!(window(&mut koemawm, "Um")["floating"], true);
    assert!(
        entry("Um", true).is_none(),
        "out of the Pilha: {}",
        bar("main").dump()
    );
    // shortcut: a pause of koemaWM's loop before a screen reader's click right after Flutuante
    // went on. Without it GTK, which ends such a click a quarter of a second later, never ends
    // this one while the test reads the tree without a pause; the cause was not found. The
    // pointer's two presses above need none, nor does the monóculo below
    koemawm.idle(&mut shell);
    seen.click(&floating);
    koemawm.run_until(&mut shell, "Flutuante off", |_, _| {
        button("Flutuante", false, true)
    });
    assert_eq!(window(&mut koemawm, "Um")["floating"], false);

    // the monóculo, with windows, on and off
    seen.click(&monocle);
    let monocle = koemawm.run_until(&mut shell, "the monóculo on", |_, _| {
        button("Monóculo", true, true)
    });
    assert!(!area(&mut koemawm)["monocle"].is_null());
    seen.click(&monocle);
    koemawm.run_until(&mut shell, "the monóculo off", |_, _| {
        button("Monóculo", false, true)
    });
    assert!(area(&mut koemawm)["monocle"].is_null());

    // the Tiling off: the layout goes, and the other two are not to be pressed
    let tiling = button("Tiling", true, true).expect("Tiling");
    seen.click(&tiling);
    koemawm.run_until(&mut shell, "the Tiling off", |_, _| button("Tiling", false, true));
    koemawm.run_until(&mut shell, "no layout", |_, _| {
        layout_named("BSP").is_none().then_some(())
    });
    assert!(button("Monóculo", false, false).is_some() && button("Flutuante", false, false).is_some());
    assert_eq!(area(&mut koemawm)["mode"], "floating");
}

/// With two monitors, each bar's Widgets of the Tiling show and change the
/// Área de Trabalho of their own monitor.
#[test]
fn the_ilhas_widgets_of_the_tiling_are_of_the_area_of_their_monitor() {
    let runtime_dir = runtime_dir("ilha-tiling-two");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"tiling_layout\", \"tiling_control\"]\n",
    );
    let seen = Seen::start("shell-ilha-tiling-two");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    koemawm.add_monitor("2", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the Tiling's button on a monitor, once it is down or not, and the layout shown there
    let tiling = |monitor: &str, down: bool| {
        let bar = island_window(&seen.screen(), "main", monitor);
        (bar.find("toggle button", "Tiling"))
            .filter(|button| button.chosen == down)
            .cloned()
    };
    let layouts = |monitor: &str| -> Vec<String> {
        let bar = island_window(&seen.screen(), "main", monitor);
        bar.names("button").into_iter().map(str::to_owned).collect()
    };
    let modes = |koemawm: &mut Koemawm| {
        let areas = asked(koemawm, r#"{"query":"workspaces"}"#);
        let areas = areas.as_array().unwrap().iter();
        let modes = areas.map(|area| format!("{} {}", area["mode"].as_str().unwrap(), area["layout"]));
        modes.collect::<Vec<_>>()
    };

    // the Tiling on the right monitor alone
    koemawm.run_until(&mut shell, "the left control", |_, _| tiling("headless-1", false));
    let right = koemawm.run_until(&mut shell, "the right control", |_, _| {
        tiling("headless-2", false)
    });
    seen.click(&right);
    koemawm.run_until(&mut shell, "the Tiling on the right", |_, _| {
        tiling("headless-2", true)
    });
    let bsp = koemawm.run_until(&mut shell, "BSP on the right", |_, _| {
        island_window(&seen.screen(), "main", "headless-2")
            .find("button", "BSP")
            .cloned()
    });
    assert!(tiling("headless-1", false).is_some() && layouts("headless-1").is_empty());
    assert_eq!(modes(&mut koemawm), ["floating null", "tiling \"bsp\""]);

    // its layout, and then the Tiling on the left, which starts with its own layout
    seen.click(&bsp);
    koemawm.run_until(&mut shell, "Colunas on the right", |_, _| {
        (layouts("headless-2") == ["Colunas"]).then_some(())
    });
    let left = tiling("headless-1", false).expect("the left control");
    seen.click(&left);
    koemawm.run_until(&mut shell, "BSP on the left", |_, _| {
        (layouts("headless-1") == ["BSP"]).then_some(())
    });
    assert_eq!(layouts("headless-2"), ["Colunas"]);
    assert_eq!(modes(&mut koemawm), ["tiling \"bsp\"", "tiling \"columns\""]);
}

/// The bar from the keyboard. Mod+B gives the keyboard to the bar of the
/// active window's monitor, on that window's icon, and no key reaches the window meanwhile; Left
/// goes to the Menu Iniciar button, whose Enter opens it; the menu key opens the icon's menu,
/// also once the icons were made anew; Up opens the icon's prévia de janela, where Delete closes
/// the window and Enter brings it; a menu or the preview keeps the keyboard while open, long
/// after the gesture; Esc, and Mod+B again, give the keyboard back to the window each time.
#[test]
fn the_bar_works_from_the_keyboard_and_gives_it_back_to_the_window() {
    const KEY_ESC: u32 = 1;
    const KEY_ENTER: u32 = 28;
    const KEY_A: u32 = 30;
    const KEY_UP: u32 = 103;
    const KEY_LEFT: u32 = 105;
    const KEY_DELETE: u32 = 111;
    const KEY_COMPOSE: u32 = 127; // the menu key
    const ALT_B: &[u32] = &[56, 48];
    let runtime_dir = runtime_dir("barra-pelo-teclado");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let left = (1280, 720);
    koemawm.add_monitor("1", left);
    koemawm.add_monitor("2", (1024, 768));
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "a bar on each monitor", |k, s| k.bars_with_blur(s, 3));
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window.clone(), (100, 100), false);
    assert!(app.sync(&mut koemawm, &mut shell).keyboard);
    // the pointer on the other monitor: the bar is the active window's
    let time = koemawm.time();
    koemawm.state.pointer_motion((1500.0, 300.0).into(), time);
    let wait = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, millis| {
        let until = Instant::now() + Duration::from_millis(millis);
        koemawm.run_until(shell, "a while", |_, _| (Instant::now() > until).then_some(()));
    };

    let window_back = |k: &Koemawm, s: &ShellSupervisor| {
        let keyboard = k.state.seat.get_keyboard().unwrap().current_focus();
        let back = keyboard == Some(KeyboardFocusTarget::Window(window.clone()));
        (back && k.bar_menus(s) == 0 && k.panels(s).is_empty()).then_some(())
    };
    let take = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        koemawm.chord(ALT_B);
        let on = koemawm.run_until(shell, "Mod+B gives the bar the keyboard", |k, s| {
            k.taskbar_with_the_keyboard(s)
        });
        assert_eq!(on, 0, "the active window's monitor, not the pointer's");
        // GTK puts the keyboard on the icon once it has it
        wait(koemawm, shell, 300);
    };

    take(&mut koemawm, &mut shell);
    // the gesture's own Alt went to the window, as every shortcut's does, before the bar had it
    assert!(!app.sync(&mut koemawm, &mut shell).keyboard);
    app.events.keys.clear();
    koemawm.type_key(KEY_A);
    koemawm.chord(ALT_B);
    koemawm.run_until(&mut shell, "Mod+B again gives it back", window_back);
    let events = app.sync(&mut koemawm, &mut shell);
    assert!(events.keyboard);
    assert!(
        events.keys.is_empty(),
        "no key reached the window meanwhile: {:?}",
        events.keys
    );

    take(&mut koemawm, &mut shell);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc gives it back", window_back);

    // Left, from the icon, is the Menu Iniciar button
    take(&mut koemawm, &mut shell);
    koemawm.type_key(KEY_LEFT);
    koemawm.type_key(KEY_ENTER);
    let panel = koemawm.run_until(&mut shell, "Enter opens the Menu Iniciar", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(panel.monitor, 0);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "its Esc gives the keyboard back", window_back);

    // a while after the gesture, past the shell's 1.5 s for koemaWM to give the keyboard, and
    // with the icons made anew meanwhile, for a new title
    take(&mut koemawm, &mut shell);
    app.toplevel.set_title("Outro título".into());
    app.surface.commit();
    app.sync(&mut koemawm, &mut shell);
    wait(&mut koemawm, &mut shell, 1700);
    koemawm.type_key(KEY_COMPOSE);
    koemawm.run_until(&mut shell, "the menu key opens the icon's menu", |k, s| {
        (k.bar_menus(s) == 1).then_some(())
    });
    wait(&mut koemawm, &mut shell, 1000);
    assert_eq!(koemawm.bar_menus(&shell), 1, "the menu stays open");
    assert!(
        !app.sync(&mut koemawm, &mut shell).keyboard,
        "and keeps the keyboard"
    );
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(
        &mut shell,
        "Esc closes the menu, the bar keeps the keyboard",
        |k, s| {
            (k.bar_menus(s) == 0)
                .then(|| k.taskbar_with_the_keyboard(s))
                .flatten()
        },
    );
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "and Esc again gives it back", window_back);

    take(&mut koemawm, &mut shell);
    wait(&mut koemawm, &mut shell, 1700);
    koemawm.type_key(KEY_UP);
    koemawm.run_until(&mut shell, "Up opens the prévia de janela", |k, s| {
        (k.bar_popups(s).len() == 1).then_some(())
    });
    wait(&mut koemawm, &mut shell, 1000);
    assert_eq!(koemawm.bar_popups(&shell).len(), 1, "the preview stays open");
    assert!(
        !app.sync(&mut koemawm, &mut shell).keyboard,
        "and keeps the keyboard"
    );
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes it, the bar keeps the keyboard", |k, s| {
        k.bar_popups(s)
            .is_empty()
            .then(|| k.taskbar_with_the_keyboard(s))
            .flatten()
    });
    koemawm.type_key(KEY_UP);
    koemawm.run_until(&mut shell, "Up opens it again", |k, s| {
        (k.bar_popups(s).len() == 1).then_some(())
    });
    wait(&mut koemawm, &mut shell, 300);
    koemawm.type_key(KEY_DELETE);
    let deadline = Instant::now() + TIMEOUT;
    while !app.sync(&mut koemawm, &mut shell).asked_to_close {
        assert!(
            Instant::now() < deadline,
            "Delete never asked the window to close"
        );
        wait(&mut koemawm, &mut shell, 50);
    }
    // the window stays, a test window not closing when asked
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes the preview", |k, s| {
        k.bar_popups(s)
            .is_empty()
            .then(|| k.taskbar_with_the_keyboard(s))
            .flatten()
    });
    // Enter on a window in the preview brings it, with the keyboard
    koemawm.type_key(KEY_UP);
    koemawm.run_until(&mut shell, "Up opens it once more", |k, s| {
        (k.bar_popups(s).len() == 1).then_some(())
    });
    wait(&mut koemawm, &mut shell, 300);
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(
        &mut shell,
        "Enter brings the window, with the keyboard",
        window_back,
    );
    wait(&mut koemawm, &mut shell, 1700);
    koemawm.run_until(&mut shell, "the keyboard stays with it", window_back);

    // of all the keys typed on the bar, only the gestures' own Alt reached the window
    let keys = &app.sync(&mut koemawm, &mut shell).keys;
    assert!(keys.iter().all(|key| *key == ALT_B[0]), "{keys:?}");
    app.events.keys.clear();
    koemawm.type_key(KEY_A);
    assert_eq!(app.sync(&mut koemawm, &mut shell).keys, [KEY_A]);
}

/// As a screen reader follows it: every item of the bar has a name, and the
/// keyboard goes along them. With no window, Mod+B starts on the Menu Iniciar button, Home and End
/// go to the bar's ends, Tab and Shift+Tab to the next item and back, Tab stopping at the end, Enter on the clock, a label, opens the calendar, and Space the Menu; with one, on its app's icon, Left and Right go
/// to the button and back, Shift+F10 opens the icon's menu, and in the prévia de janela Right goes
/// to the second window, Delete closes it and the keyboard goes to the other, which Enter brings;
/// Enter on another app's icon brings its window. A click on a window takes the keyboard, and the bar asks for it no more; the Koema Shell dying
/// with it gives it back.
#[test]
fn the_bars_keys_go_along_its_named_items_and_every_way_out_gives_the_keyboard_back() {
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    const KEY_ENTER: u32 = 28;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_SPACE: u32 = 57;
    const KEY_F10: u32 = 68;
    const KEY_HOME: u32 = 102;
    const KEY_UP: u32 = 103;
    const KEY_LEFT: u32 = 105;
    const KEY_RIGHT: u32 = 106;
    const KEY_END: u32 = 107;
    const KEY_DELETE: u32 = 111;
    const ALT_B: &[u32] = &[56, 48];
    let runtime_dir = runtime_dir("barra-pelo-teclado-itens");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-barra-pelo-teclado");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));

    let take = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        koemawm.chord(ALT_B);
        koemawm.run_until(shell, "Mod+B gives the bar the keyboard", |k, s| {
            k.taskbar_with_the_keyboard(s)
        });
    };
    let focus_where = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, on: &dyn Fn(&str) -> bool| {
        focused_where(koemawm, shell, &seen, on)
    };
    let focus_on = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, name: &str| {
        focus_where(koemawm, shell, &|on| on == name).1
    };
    let bar_asks = |k: &Koemawm| {
        (k.outputs.iter()).any(|output| {
            (layer_map_for_output(output).layers())
                .any(|l| l.namespace() == "koema-taskbar" && l.can_receive_keyboard_focus())
        })
    };

    take(&mut koemawm, &mut shell);
    let screen = focus_on(&mut koemawm, &mut shell, "Menu Iniciar");
    let buttons = screen.all("button");
    assert!(
        buttons.iter().all(|button| !button.name.is_empty()),
        "every item has a name: {}",
        screen.dump()
    );
    let (first, last) = (&buttons[0].name, &buttons[buttons.len() - 1].name);
    koemawm.type_key(KEY_END);
    focus_on(&mut koemawm, &mut shell, last);
    koemawm.type_key(KEY_HOME);
    focus_on(&mut koemawm, &mut shell, first);
    // Tab to the next item, Shift+Tab back
    koemawm.type_key(KEY_TAB);
    let (next, _) = focus_where(&mut koemawm, &mut shell, &|on| on != first.as_str());
    koemawm.chord(&[KEY_LEFTSHIFT, KEY_TAB]);
    focus_on(&mut koemawm, &mut shell, first);
    koemawm.type_key(KEY_END);
    focus_on(&mut koemawm, &mut shell, last);
    koemawm.type_key(KEY_TAB);
    focus_on(&mut koemawm, &mut shell, last);
    koemawm.type_key(KEY_HOME);
    koemawm.type_key(KEY_TAB);
    focus_on(&mut koemawm, &mut shell, &next);
    // from the end, left of the strip, the clock, a label, whose Enter opens the calendar
    koemawm.type_key(KEY_END);
    focus_on(&mut koemawm, &mut shell, last);
    koemawm.type_key(KEY_LEFT);
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(&mut shell, "Enter on the clock opens the calendar", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "its Esc closes it", |k, s| k.no_panel(s, None));
    take(&mut koemawm, &mut shell);
    focus_on(&mut koemawm, &mut shell, "Menu Iniciar");
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc lets the keyboard go", |k, s| k.no_panel(s, None));
    take(&mut koemawm, &mut shell);
    focus_on(&mut koemawm, &mut shell, "Menu Iniciar");
    koemawm.type_key(KEY_SPACE);
    koemawm.run_until(&mut shell, "Space opens the Menu", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "its Esc closes it", |k, s| k.no_panel(s, None));

    let mut first_app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Primeira");
    let first_window = koemawm.state.focused_window().expect("the first window");
    let mut second_app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Segunda");
    let second_window = koemawm.state.focused_window().expect("the second window");
    koemawm
        .state
        .space
        .map_element(first_window.clone(), (100, 100), false);
    koemawm
        .state
        .space
        .map_element(second_window.clone(), (400, 100), false);
    let window_back = |k: &Koemawm, s: &ShellSupervisor, window: &WindowElement| {
        let keyboard = k.state.seat.get_keyboard().unwrap().current_focus();
        let back = keyboard == Some(KeyboardFocusTarget::Window(window.clone()));
        (back && k.bar_menus(s) == 0 && k.panels(s).is_empty()).then_some(())
    };

    // on the active window's app icon; Left is the Menu Iniciar button, and Right back
    take(&mut koemawm, &mut shell);
    let (icon, _) = focus_where(&mut koemawm, &mut shell, &|on| on != "Menu Iniciar");
    koemawm.type_key(KEY_LEFT);
    focus_on(&mut koemawm, &mut shell, "Menu Iniciar");
    koemawm.type_key(KEY_RIGHT);
    focus_on(&mut koemawm, &mut shell, &icon);
    koemawm.chord(&[KEY_LEFTSHIFT, KEY_F10]);
    koemawm.run_until(&mut shell, "Shift+F10 opens the icon's menu", |k, s| {
        (k.bar_menus(s) == 1).then_some(())
    });
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes it, the bar keeps the keyboard", |k, s| {
        (k.bar_menus(s) == 0)
            .then(|| k.taskbar_with_the_keyboard(s))
            .flatten()
    });

    // the preview: on the first window, Right to the second, whose Delete asks it to close and
    // puts the keyboard on the first, which Enter brings. The bar has the keyboard as soon as the
    // menu is gone, but GTK puts the focus back on the icon a moment later (seen under load, in
    // the Arch container: an Up before that is lost), so wait for the icon first.
    focus_on(&mut koemawm, &mut shell, &icon);
    koemawm.type_key(KEY_UP);
    koemawm.run_until(&mut shell, "Up opens the preview", |k, s| {
        (k.bar_popups(s).len() == 1).then_some(())
    });
    focus_on(&mut koemawm, &mut shell, "Primeira");
    koemawm.type_key(KEY_RIGHT);
    focus_on(&mut koemawm, &mut shell, "Segunda");
    koemawm.type_key(KEY_DELETE);
    focus_on(&mut koemawm, &mut shell, "Primeira");
    assert!(second_app.sync(&mut koemawm, &mut shell).asked_to_close);
    assert!(!first_app.sync(&mut koemawm, &mut shell).asked_to_close);
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(
        &mut shell,
        "Enter brings the first window, with the keyboard",
        |k, s| window_back(k, s, &first_window),
    );

    // Enter on another app's icon brings its window, with the keyboard
    let mut other = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Outro", "Outra");
    let other_window = koemawm.state.focused_window().expect("the other app's window");
    koemawm
        .state
        .space
        .map_element(other_window.clone(), (800, 100), false);
    take(&mut koemawm, &mut shell);
    let (other_icon, _) = focus_where(&mut koemawm, &mut shell, &|on| on != "Menu Iniciar");
    assert_ne!(other_icon, icon, "on the active window's app");
    // its menu closed, the icons made anew meanwhile (a new title), the keyboard is back on it
    koemawm.chord(&[KEY_LEFTSHIFT, KEY_F10]);
    koemawm.run_until(&mut shell, "Shift+F10 opens the other app's menu", |k, s| {
        (k.bar_menus(s) == 1).then_some(())
    });
    other.toplevel.set_title("Outra, renomeada".into());
    other.surface.commit();
    other.sync(&mut koemawm, &mut shell);
    let until = Instant::now() + Duration::from_millis(500);
    koemawm.run_until(&mut shell, "a while", |_, _| {
        (Instant::now() > until).then_some(())
    });
    koemawm.type_key(KEY_ESC);
    // the icon is named for the window, whose title changed
    focus_on(&mut koemawm, &mut shell, "Outra, renomeada");
    koemawm.type_key(KEY_LEFT);
    focus_on(&mut koemawm, &mut shell, &icon);
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(
        &mut shell,
        "Enter brings the app's window, with the keyboard",
        |k, s| window_back(k, s, &first_window),
    );

    // a click on a window while the bar has the keyboard: the window has it, and the bar, once
    // the shell's 1.5 s after the gesture are over, asks for it no more
    take(&mut koemawm, &mut shell);
    koemawm.press_and_release((500.0, 175.0));
    koemawm.run_until(&mut shell, "the click gives the window the keyboard", |k, s| {
        window_back(k, s, &second_window)
    });
    koemawm.run_until(&mut shell, "and the bar asks for it no more", |k, _| {
        (!bar_asks(k)).then_some(())
    });

    // the Koema Shell dying with the keyboard on its bar gives it back
    take(&mut koemawm, &mut shell);
    let pid = shell.pid().expect("the shell runs");
    std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()
        .unwrap();
    koemawm.run_until(&mut shell, "the window has the keyboard back", |k, _| {
        let keyboard = k.state.seat.get_keyboard().unwrap().current_focus();
        (keyboard == Some(KeyboardFocusTarget::Window(second_window.clone()))).then_some(())
    });
}

/// The bar's item, or the preview's window, the screen reader says has the keyboard once it is
/// one `on` takes: its name, and what the reader saw. The reader's answers wait for GTK, which may
/// wait for koemaWM: asked between turns.
fn focused_where(
    koemawm: &mut Koemawm,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    on: &dyn Fn(&str) -> bool,
) -> (String, seen::Screen) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        for _ in 0..20 {
            koemawm.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
        let screen = seen.screen();
        let focused: Vec<_> = (screen.nodes().iter())
            .filter(|node| node.focused && node.role == "button")
            .map(|node| node.name.clone())
            .collect();
        if let [name] = &focused[..]
            && on(name)
        {
            return (name.clone(), screen);
        }
        assert!(
            Instant::now() < deadline,
            "the keyboard never where asked, but on {focused:?}, in\n{}",
            screen.dump()
        );
    }
}

/// Windows that really close from the prévia de janela opened with Up. Of
/// two, Delete closes the second and the keyboard stays on the first, the arrows never landing on
/// the one gone; Delete on the last closes it and the preview, the bar keeping the keyboard, on
/// one of its items, until Esc.
#[test]
fn windows_closed_from_the_preview_by_the_keyboard_go_and_the_keyboard_stays_on_the_bar() {
    const KEY_ESC: u32 = 1;
    const KEY_UP: u32 = 103;
    const KEY_RIGHT: u32 = 106;
    const KEY_DELETE: u32 = 111;
    const ALT_B: &[u32] = &[56, 48];
    let runtime_dir = runtime_dir("barra-pelo-teclado-fechar");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-barra-pelo-teclado-fechar");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let mut first = Some(TestWindow::open(
        &mut koemawm,
        &mut shell,
        "org.koemaos.TestApp",
        "Primeira",
    ));
    let mut second = Some(TestWindow::open(
        &mut koemawm,
        &mut shell,
        "org.koemaos.TestApp",
        "Segunda",
    ));
    let windows = |k: &Koemawm| k.state.space.elements().count();
    let closes = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, mut asked: TestWindow| {
        let deadline = Instant::now() + TIMEOUT;
        while !asked.sync(koemawm, shell).asked_to_close {
            assert!(
                Instant::now() < deadline,
                "Delete never asked the window to close"
            );
            koemawm.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
        drop(asked); // the app closes the window, as asked
    };

    koemawm.chord(ALT_B);
    koemawm.run_until(&mut shell, "the bar has the keyboard", |k, s| {
        k.taskbar_with_the_keyboard(s)
    });
    koemawm.type_key(KEY_UP);
    koemawm.run_until(&mut shell, "Up opens the preview", |k, s| {
        (k.bar_popups(s).len() == 1).then_some(())
    });
    focused_where(&mut koemawm, &mut shell, &seen, &|on| on == "Primeira");
    koemawm.type_key(KEY_RIGHT);
    focused_where(&mut koemawm, &mut shell, &seen, &|on| on == "Segunda");
    koemawm.type_key(KEY_DELETE);
    closes(&mut koemawm, &mut shell, second.take().unwrap());
    koemawm.run_until(&mut shell, "the second window gone", |k, _| {
        (windows(k) == 1).then_some(())
    });
    focused_where(&mut koemawm, &mut shell, &seen, &|on| on == "Primeira");
    koemawm.type_key(KEY_RIGHT);
    koemawm.type_key(KEY_RIGHT);
    let (_, screen) = focused_where(&mut koemawm, &mut shell, &seen, &|on| on == "Primeira");
    assert!(screen.find("button", "Segunda").is_none(), "{}", screen.dump());

    koemawm.type_key(KEY_DELETE);
    closes(&mut koemawm, &mut shell, first.take().unwrap());
    koemawm.run_until(
        &mut shell,
        "the preview goes with the last window, the bar keeps the keyboard",
        |k, s| {
            (windows(k) == 0 && k.bar_popups(s).is_empty())
                .then(|| k.taskbar_with_the_keyboard(s))
                .flatten()
        },
    );
    // on an item of the bar, the app's icon gone with its last window
    focused_where(&mut koemawm, &mut shell, &seen, &|_| true);
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc lets it go", |k, s| {
        k.taskbar_with_the_keyboard(s).is_none().then_some(())
    });
}

/// Mod+B twice gives the keyboard back to the window, whatever the time
/// between the two: across koemaWM's second for the bar to take it and the shell's 1.5 s before it
/// forgets. The next key reaches the window.
#[test]
fn mod_b_twice_at_any_pace_gives_the_window_the_next_key() {
    const KEY_X: u32 = 45;
    const KEY_LEFTALT: u32 = 56;
    const ALT_B: &[u32] = &[56, 48];
    let runtime_dir = runtime_dir("barra-pelo-teclado-duas-vezes");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela");
    let wait = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, ms: u64| {
        let until = Instant::now() + Duration::from_millis(ms);
        koemawm.run_until(shell, "a while", |_, _| (Instant::now() > until).then_some(()));
    };
    for ms in [200, 500, 900, 1000, 1100, 1400, 1500, 1600, 2000] {
        koemawm.chord(ALT_B);
        wait(&mut koemawm, &mut shell, ms);
        koemawm.chord(ALT_B);
        wait(&mut koemawm, &mut shell, 50);
        app.sync(&mut koemawm, &mut shell);
        app.events.keys.clear();
        koemawm.type_key(KEY_X);
        wait(&mut koemawm, &mut shell, 100);
        // the chord's Alt reaches the window, as any shortcut's
        let keys: Vec<u32> = (app.sync(&mut koemawm, &mut shell).keys.iter())
            .copied()
            .filter(|&key| key != KEY_LEFTALT)
            .collect();
        assert_eq!(keys, [KEY_X], "{ms} ms apart");
        wait(&mut koemawm, &mut shell, 2000);
    }
}

/// A tray item's menu, opened from the keyboard and closed by Esc, gives
/// the keyboard back to the item, though the tray made its buttons anew meanwhile.
#[test]
fn the_keyboard_goes_back_to_the_tray_item_whose_menu_it_closed() {
    use glib::variant::ToVariant;
    const KEY_ESC: u32 = 1;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_F10: u32 = 68;
    const KEY_LEFT: u32 = 105;
    const KEY_END: u32 = 107;
    const ALT_B: &[u32] = &[56, 48];
    let runtime_dir = runtime_dir("barra-pelo-teclado-bandeja");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("barra-pelo-teclado-bandeja");
    let seen = Seen::start("shell-barra-pelo-teclado-bandeja");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    koemawm.run_until(&mut shell, "the shell is the tray's watcher", |_, _| {
        owner(&bus.connect(), "org.kde.StatusNotifierWatcher")
    });
    let entries = vec![private_tray::menu_entry(
        1,
        &[("label", "Abrir".to_variant())],
        &[],
    )];
    let app = private_tray::on_its_own_thread(&bus.address, "Área de transferência", entries);
    koemawm.run_until(&mut shell, "the item on the bar", |_, _| {
        seen.screen().find("button", "Área de transferência").map(|_| ())
    });

    koemawm.chord(ALT_B);
    koemawm.run_until(&mut shell, "Mod+B gives the bar the keyboard", |k, s| {
        k.taskbar_with_the_keyboard(s)
    });
    let (mut on, _) = focused_where(&mut koemawm, &mut shell, &seen, &|_| true);
    koemawm.type_key(KEY_END);
    for _ in 0..8 {
        if on == "Área de transferência" {
            break;
        }
        koemawm.type_key(KEY_LEFT);
        let was = on.clone();
        on = focused_where(&mut koemawm, &mut shell, &seen, &|now| now != was).0;
    }
    assert_eq!(on, "Área de transferência", "the arrows reach the item");
    koemawm.chord(&[KEY_LEFTSHIFT, KEY_F10]);
    koemawm.run_until(&mut shell, "Shift+F10 opens its menu", |k, s| {
        (k.bar_menus(s) == 1).then_some(())
    });
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc closes it", |k, s| {
        (k.bar_menus(s) == 0)
            .then(|| k.taskbar_with_the_keyboard(s))
            .flatten()
    });
    focused_where(&mut koemawm, &mut shell, &seen, &|on| {
        on == "Área de transferência"
    });
    app.close_sync(None::<&gio::Cancellable>).unwrap();
}

/// With the keyboard on the bar, its item has the outline, as long as the
/// keyboard is there: GTK takes it off by itself 3 s after it showed it. On an item, on the
/// clock, and on a window of the preview, each watched for 4 s; and at Mod+B right after the
/// preview brought a window.
#[test]
fn the_outline_stays_where_the_keyboard_is_on_the_bar_and_in_the_preview() {
    const KEY_ESC: u32 = 1;
    const KEY_ENTER: u32 = 28;
    const KEY_UP: u32 = 103;
    const KEY_LEFT: u32 = 105;
    const KEY_END: u32 = 107;
    const ALT_B: &[u32] = &[56, 48];
    let runtime_dir = runtime_dir("barra-pelo-teclado-contorno");
    pin(&runtime_dir, &[]);
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let _app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Janela");
    let bar = koemawm.bar(&shell, &output).unwrap().geometry;
    // the Tema escuro's accent, which also underlines the Área's button and the active app's
    // icon, at their bottom: counted in a box above that
    let accent = |rgba: &[u8], (left, top, right, bottom): (i32, i32, i32, i32)| {
        let mut n = 0;
        for y in top..bottom {
            for x in left..right {
                let i = ((y * size.0 + x) * 4) as usize;
                let near = |at: usize, to: i32| (i32::from(rgba[i + at]) - to).abs() < 25;
                n += usize::from(near(0, 74) && near(1, 144) && near(2, 226));
            }
        }
        n
    };
    let screen = std::cell::RefCell::new(camera::Screen::new(&output));
    // the fewest accent pixels in `area` over `ms`, frame by frame
    let fewest = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, area, ms| {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut fewest = usize::MAX;
        while Instant::now() < until {
            koemawm.turn(shell);
            fewest = fewest.min(accent(
                &screen.borrow_mut().frame(&mut koemawm.state, false),
                area,
            ));
            thread::sleep(Duration::from_millis(5));
        }
        fewest
    };
    // waits for the outline to be there (more than `above` accent pixels in `area` for 300 ms);
    // how long the shell takes to move it is not what the test is about
    let settle = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, area, above| {
        let deadline = Instant::now() + TIMEOUT;
        while fewest(koemawm, shell, area, 300) <= above {
            assert!(Instant::now() < deadline, "the outline came, in {area:?}");
        }
    };
    let items = (0, bar.loc.y, size.0, bar.loc.y + bar.size.h / 2);
    let clock = (size.0 - 200, bar.loc.y, size.0, bar.loc.y + bar.size.h / 2);
    let unseen = fewest(&mut koemawm, &mut shell, items, 300);

    koemawm.chord(ALT_B);
    koemawm.run_until(&mut shell, "Mod+B gives the bar the keyboard", |k, s| {
        k.taskbar_with_the_keyboard(s)
    });
    settle(&mut koemawm, &mut shell, items, unseen + 50);
    let outlined = fewest(&mut koemawm, &mut shell, items, 4000);
    assert!(
        outlined > unseen + 50,
        "the icon's outline stays: {unseen} → {outlined}"
    );
    koemawm.type_key(KEY_END);
    koemawm.type_key(KEY_LEFT);
    settle(&mut koemawm, &mut shell, clock, 50);
    let on_clock = fewest(&mut koemawm, &mut shell, clock, 4000);
    assert!(on_clock > 50, "the clock's outline stays: {on_clock}");

    // Esc, and Mod+B again: on the active window's app icon
    koemawm.type_key(KEY_ESC);
    koemawm.run_until(&mut shell, "Esc lets the keyboard go", |k, s| {
        k.taskbar_with_the_keyboard(s).is_none().then_some(())
    });
    koemawm.chord(ALT_B);
    koemawm.run_until(&mut shell, "Mod+B again", |k, s| k.taskbar_with_the_keyboard(s));
    settle(&mut koemawm, &mut shell, items, unseen + 50);
    let icon = fewest(&mut koemawm, &mut shell, items, 300);
    assert!(icon > unseen + 50, "back on the app's icon: {icon}");
    koemawm.type_key(KEY_UP);
    let preview = koemawm.run_until(&mut shell, "Up opens the preview", |k, s| {
        (k.bar_popups(s).into_iter()).find(|popup| !popup.is_empty())
    });
    // the top of the preview, where the outline's top line is, not the active window's underline
    let (x, y) = (preview.loc.x, preview.loc.y);
    let top = (x, y, x + preview.size.w, y + 20);
    settle(&mut koemawm, &mut shell, top, 200);
    let in_preview = fewest(&mut koemawm, &mut shell, top, 4000);
    assert!(
        in_preview > 200,
        "the preview's window has the outline: {in_preview}"
    );

    // Enter brings the window, the keyboard leaving the preview and not the bar, which GTK
    // still holds active: Mod+B at once puts the keyboard, and the outline, on the icon again
    koemawm.type_key(KEY_ENTER);
    koemawm.run_until(&mut shell, "Enter brings the window", |k, s| {
        (k.bar_popups(s).is_empty() && k.state.focused_window().is_some()).then_some(())
    });
    let gone = fewest(&mut koemawm, &mut shell, items, 300);
    koemawm.chord(ALT_B);
    koemawm.run_until(&mut shell, "Mod+B after the preview", |k, s| {
        k.taskbar_with_the_keyboard(s)
    });
    settle(&mut koemawm, &mut shell, items, gone + 30);
    let again = fewest(&mut koemawm, &mut shell, items, 300);
    assert!(again > gone + 30, "outlined again: {gone} → {again}");
}

// The volume, microphone, brightness and media keys.

/// The window of the indicator the keys show, by the title it has.
const INDICATOR: &str = "Indicador de teclas";
const KEY_MUTE: u32 = 113;
const KEY_VOLUME_DOWN: u32 = 114;
const KEY_VOLUME_UP: u32 = 115;
const KEY_PLAY_PAUSE: u32 = 164;
const KEY_NEXT: u32 = 163;
const KEY_PREVIOUS: u32 = 165;
const KEY_STOP: u32 = 166;
const KEY_BRIGHTNESS_DOWN: u32 = 224;
const KEY_BRIGHTNESS_UP: u32 = 225;
const KEY_MIC_MUTE: u32 = 248;

/// Presses `key`, and again every two seconds, until `done`: a key pressed before the shell has
/// read what it changes is lost, as one is that nothing listens to. Only for the first key of a
/// test, whose effect is then one the test waits for before it counts on a second.
fn press_until(koemawm: &mut Koemawm, shell: &mut ShellSupervisor, key: u32, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    let mut next = Instant::now();
    loop {
        // the compositor first: the shell may be waiting for it, and the screen is read from it
        koemawm.turn(shell);
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "key {key} had its effect");
        if Instant::now() >= next {
            koemawm.type_key(key);
            next = Instant::now() + Duration::from_secs(2);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// The volume keys change the volume of the private sound server's default output 5% at a
/// notch of the wheel, as the Ilha does, up to 100% and no further; the mute key mutes and
/// unmutes; the microphone key does the same to the default input. Each shows the indicator,
/// which goes by itself, takes no click, and is no Notificação: the Histórico stays empty.
#[test]
fn the_volume_and_microphone_keys_change_the_server_and_show_an_indicator_that_goes() {
    let runtime_dir = runtime_dir("teclas-volume");
    let Some(sound) = private_sound::Sound::start_with_microphones("runtime-teclas-volume", &["a"], &["mic"])
    else {
        return;
    };
    sound.set_default_source("mic");
    let volume = || sound.pactl(&["get-sink-volume", "a"]);
    let muted = |what: &str, name: &str| sound.pactl(&[what, name]).contains("yes");
    sound.pactl(&["set-sink-volume", "a", "90%"]);
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nright = [\"volume\", \"notifications\"]\n",
    );
    let bus = Bus::start("with-koemawm-teclas-volume");
    let seen = Seen::start("shell-teclas-volume");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let indicator = || seen.screen().window(INDICATOR);
    // the Widget of the Ilha says when the shell has read the server
    koemawm.run_until(&mut shell, "the volume of the server read", |_, _| {
        island_window(&seen.screen(), "main", "headless-1")
            .find("button", "Volume")
            .filter(|button| seen.description(button) == "Volume: 90%")
            .map(|_| ())
    });
    koemawm.type_key(KEY_VOLUME_UP);
    koemawm.run_until(&mut shell, "95% on the server", |_, _| {
        volume().contains(" 95% ").then_some(())
    });
    koemawm.run_until(&mut shell, "the indicator", |_, _| {
        indicator().says("Volume: 95%").then_some(())
    });
    // the bar of the level is there
    assert!(
        !indicator().all("progress bar").is_empty(),
        "{}",
        indicator().dump()
    );
    // it takes no click: its input region is empty, so the pointer goes through to what is under
    let takes_no_click = |koemawm: &Koemawm| {
        let map = layer_map_for_output(&koemawm.outputs[0]);
        let layer = map.layers().find(|l| l.namespace() == "koema-osd");
        let input = with_states(layer.expect("the indicator").wl_surface(), |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            attributes.current().input_region.clone()
        });
        input.is_some_and(|region| region.rects.is_empty())
    };
    koemawm.run_until(&mut shell, "an empty input region", |k, _| {
        takes_no_click(k).then_some(())
    });

    koemawm.type_key(KEY_VOLUME_UP);
    koemawm.run_until(&mut shell, "100% on the server", |_, _| {
        volume().contains(" 100% ").then_some(())
    });
    koemawm.type_key(KEY_VOLUME_UP);
    koemawm.idle(&mut shell);
    assert!(volume().contains(" 100% "), "stops at 100%");
    koemawm.type_key(KEY_VOLUME_DOWN);
    koemawm.run_until(&mut shell, "95% again", |_, _| {
        (volume().contains(" 95% ") && indicator().says("Volume: 95%")).then_some(())
    });

    koemawm.type_key(KEY_MUTE);
    koemawm.run_until(&mut shell, "muted", |_, _| {
        (muted("get-sink-mute", "a") && indicator().says("Volume: mudo")).then_some(())
    });
    koemawm.type_key(KEY_MUTE);
    koemawm.run_until(&mut shell, "unmuted", |_, _| {
        (!muted("get-sink-mute", "a") && indicator().says("Volume: 95%")).then_some(())
    });

    // the inputs are read a little after the output: the key is pressed till one answers
    press_until(&mut koemawm, &mut shell, KEY_MIC_MUTE, || {
        muted("get-source-mute", "mic")
    });
    koemawm.run_until(&mut shell, "the microphone muted", |_, _| {
        (muted("get-source-mute", "mic") && indicator().says("Microfone mudo")).then_some(())
    });
    koemawm.type_key(KEY_MIC_MUTE);
    koemawm.run_until(&mut shell, "the microphone back", |_, _| {
        (!muted("get-source-mute", "mic") && indicator().says("Microfone ligado")).then_some(())
    });

    // it goes by itself
    koemawm.run_until(&mut shell, "the indicator gone", |_, _| {
        indicator().nodes().is_empty().then_some(())
    });
    // shown again, it still takes no click
    koemawm.type_key(KEY_VOLUME_DOWN);
    koemawm.run_until(&mut shell, "the indicator again", |k, _| {
        k.layers()
            .iter()
            .flatten()
            .any(|name| name == "koema-osd")
            .then_some(())
    });
    koemawm.run_until(&mut shell, "an empty input region, the second time", |k, _| {
        takes_no_click(k).then_some(())
    });
    // and it was no Notificação: the Ilha's count of them, which shows once there is one, is not
    // there; a real one makes it show
    let count = || {
        island_window(&seen.screen(), "main", "headless-1")
            .find("button", "Notificações")
            .cloned()
    };
    assert!(count().is_none(), "no Notificação from the keys");
    notify(&bus, "de verdade", 500, 1);
    koemawm.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1));
    koemawm.run_until(&mut shell, "its Aviso gone", |k, _| k.avisos_when(0));
    koemawm.run_until(&mut shell, "the count, for a real one", |_, _| count());
}

/// The brightness keys ask logind for 5% more or less than what was asked last, never below the
/// floor, on the fake backlight folder, and show the level; a key from another session in front
/// shows nothing and asks nothing.
#[test]
fn the_brightness_keys_ask_logind_for_five_percent_and_show_the_level() {
    use private_logind::Logind;
    let runtime_dir = runtime_dir("teclas-brilho");
    pin(&runtime_dir, &[]);
    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    let backlights = runtime_dir.join("backlight");
    logind.script.lock().unwrap().backlights = Some(backlights.clone());
    let device = backlights.join("intel_backlight");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("type"), "raw\n").unwrap();
    std::fs::write(device.join("max_brightness"), "400\n").unwrap();
    std::fs::write(device.join("brightness"), "120\n").unwrap();
    let seen = Seen::start("shell-teclas-brilho");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let indicator = || seen.screen().window(INDICATOR);
    let dimmed = || logind.dimmed();
    let device_name = "intel_backlight".to_owned();

    // logind answers once the shell knows it is there: the first key may come too soon
    press_until(&mut koemawm, &mut shell, KEY_BRIGHTNESS_UP, || {
        !dimmed().is_empty()
    });
    koemawm.run_until(&mut shell, "35% shown", |_, _| {
        indicator().says("Brilho: 35%").then_some(())
    });
    assert_eq!(dimmed()[0], ("backlight".to_owned(), device_name.clone(), 140));
    koemawm.type_key(KEY_BRIGHTNESS_DOWN);
    koemawm.type_key(KEY_BRIGHTNESS_DOWN);
    koemawm.run_until(&mut shell, "25% shown", |_, _| {
        indicator().says("Brilho: 25%").then_some(())
    });
    // the indicator shows what a key heads for at once; logind hears of it a moment later
    koemawm.run_until(&mut shell, "100 asked of logind", |_, _| {
        (dimmed().last().map(|asked| asked.2) == Some(100)).then_some(())
    });
    // down to the floor, a step each, never below it and never 0
    for percent in [20, 15, 10, 5] {
        koemawm.type_key(KEY_BRIGHTNESS_DOWN);
        let text = format!("Brilho: {percent}%");
        koemawm.run_until(&mut shell, &text, |_, _| indicator().says(&text).then_some(()));
    }
    koemawm.run_until(&mut shell, "20 asked of logind", |_, _| {
        (dimmed().last().map(|asked| asked.2) == Some(20)).then_some(())
    });
    let asked = dimmed().len();
    koemawm.type_key(KEY_BRIGHTNESS_DOWN);
    koemawm.run_until(&mut shell, "the floor shown again", |_, _| {
        indicator().says("Brilho: 5%").then_some(())
    });
    assert_eq!(dimmed().len(), asked, "nothing asked at the floor");

    // another session in front: logind refuses, and the keys then show nothing
    logind.script.lock().unwrap().in_foreground = false;
    koemawm.type_key(KEY_BRIGHTNESS_UP);
    koemawm.run_until(&mut shell, "the key shown, not yet refused", |_, _| {
        indicator().says("Brilho: 10%").then_some(())
    });
    koemawm.run_until(&mut shell, "the indicator gone", |_, _| {
        indicator().nodes().is_empty().then_some(())
    });
    let asked = dimmed().len();
    koemawm.type_key(KEY_BRIGHTNESS_UP);
    koemawm.idle(&mut shell);
    assert_eq!(dimmed().len(), asked, "nothing asked once refused");
    assert!(indicator().nodes().is_empty(), "nothing shown once refused");
}

/// The media keys reach the player the Ilha's media Widget shows, as its buttons do: play or
/// pause by what it is doing, next, previous and stop. They show no indicator: the Widget does.
#[test]
fn the_media_keys_reach_the_player_and_show_no_indicator() {
    use fake_player::{FakePlayer, song};
    let runtime_dir = runtime_dir("teclas-midia");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-teclas-midia");
    let player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        song("Águas de Março", &["Elis Regina"], "Playing"),
    );
    let seen = Seen::start("shell-teclas-midia");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    // the player is known once a key reaches it
    press_until(&mut koemawm, &mut shell, KEY_PLAY_PAUSE, || {
        !player.calls().is_empty()
    });
    assert_eq!(player.calls()[0], "Pause", "it was playing");
    player.set(|state| state.status = "Paused");
    koemawm.idle(&mut shell);
    let before = player.calls().len();
    koemawm.type_key(KEY_NEXT);
    koemawm.type_key(KEY_PREVIOUS);
    koemawm.type_key(KEY_PLAY_PAUSE);
    koemawm.run_until(&mut shell, "the calls", |_, _| {
        (player.calls().len() >= before + 3).then_some(())
    });
    assert_eq!(player.calls()[before..], ["Next", "Previous", "Play"]);
    // a stopped player has nothing to stop; one that plays is stopped
    player.set(|state| state.status = "Playing");
    koemawm.idle(&mut shell);
    koemawm.type_key(KEY_STOP);
    koemawm.run_until(&mut shell, "stop", |_, _| {
        (player.calls().last().is_some_and(|call| call == "Stop")).then_some(())
    });
    assert!(seen.screen().window(INDICATOR).nodes().is_empty());
}

/// Without a screen the system dims, the brightness keys go to the external monitors that
/// answer over the cable: the first key, before any is read, only asks for the reading; the next
/// writes the monitor's step, 5% less or more, and shows the level.
#[test]
fn the_brightness_keys_reach_the_external_monitors_when_there_is_no_backlight() {
    let runtime_dir = runtime_dir("teclas-ddc");
    pin(&runtime_dir, &[]);
    let ddc = runtime_dir.join("ddcutil");
    std::fs::create_dir_all(&ddc).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_ddcutil.sh");
    std::os::unix::fs::symlink(&script, ddc.join("ddcutil")).unwrap();
    std::fs::write(
        ddc.join("detect"),
        "Display 1\n   I2C bus:          /dev/i2c-5\n   DRM connector:    card1-DP-1\n   Monitor:          ACM:Tela A:SN1\n\n",
    )
    .unwrap();
    std::fs::write(ddc.join("bus-5"), "90\n").unwrap();
    let written = || std::fs::read_to_string(ddc.join("bus-5")).unwrap_or_default();
    let seen = Seen::start("shell-teclas-ddc");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let indicator = || seen.screen().window(INDICATOR);

    // pressed until the monitor is read and written: the first key reads, a later one writes
    press_until(&mut koemawm, &mut shell, KEY_BRIGHTNESS_DOWN, || {
        written() == "85\n"
    });
    koemawm.type_key(KEY_BRIGHTNESS_UP);
    koemawm.run_until(&mut shell, "90 written and shown", |_, _| {
        (written() == "90\n" && indicator().says("Brilho: 90%")).then_some(())
    });
}

// The screenshots.

/// koemaWM tells the Shell of a screenshot it took: the Shell posts the aviso "Captura salva" with
/// the picture's name, as any app does, so it is in the Histórico too; a click on it opens the
/// picture in the program the system has for PNG, here a program of the test's own; a second
/// screenshot takes the place of the aviso; one that could not be saved says so and offers no
/// click. (The picture itself, its folder and the clipboard are koemaWM's own test:
/// `crates/koemawm/tests/screenshots.rs`.)
#[test]
fn a_screenshot_is_told_as_an_aviso_in_the_historico_and_its_click_opens_the_picture() {
    let runtime_dir = runtime_dir("captura");
    // the program the system has for PNG pictures writes down what it was asked to open
    let opened = runtime_dir.join("opened");
    let script = runtime_dir.join("viewer.sh");
    executable_file::write_executable(
        &script,
        format!(
            "#!/bin/sh\nprintf %s \"$1\" > \"{0}.new\" && mv \"{0}.new\" \"{0}\"\n",
            opened.display()
        ),
    );
    let applications = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&applications).unwrap();
    std::fs::write(
        applications.join("org.koemaos.Viewer.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Visualizador\nExec=\"{}\" %f\nMimeType=image/png;\nNoDisplay=true\n",
            script.display()
        ),
    )
    .unwrap();
    let config = runtime_dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("mimeapps.list"),
        "[Default Applications]\nimage/png=org.koemaos.Viewer.desktop\n",
    )
    .unwrap();
    // a picture, in a folder of the test's own
    let pictures = runtime_dir.join("Capturas de tela");
    std::fs::create_dir_all(&pictures).unwrap();
    let file = pictures.join("Captura de tela de 2026-12-09 15-04-33.png");
    {
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(&file).unwrap()),
            4,
            4,
        );
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[200; 48])
            .unwrap();
    }

    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"notifications\"]\n",
    );
    let bus = Bus::start("with-koemawm-captura");
    let probe = bus.connect();
    let seen = Seen::start("shell-captura");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    koemawm.run_until(&mut shell, "the shell answering, and its Ilha", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });

    let path = file.to_string_lossy().into_owned();
    koemawm.state.tell_screenshot(&path);
    let aviso = koemawm.run_until(&mut shell, "its Aviso", |k, _| k.avisos_when(1))[0].geometry;
    koemawm.run_until(&mut shell, "what it says, and in the Histórico", |_, _| {
        let aviso = seen.screen().window("Koema Shell: Captura salva");
        (aviso.says("Captura de tela de 2026-12-09 15-04-33.png") && bar().names("label") == ["1"])
            .then_some(())
    });
    assert!(!opened.exists());

    // a click on the Aviso opens the picture
    let at = (
        f64::from(aviso.loc.x + aviso.size.w / 2),
        f64::from(aviso.loc.y + 14),
    );
    koemawm.click_until(&mut shell, at, "the picture opened", |_| opened.exists());
    let uri = std::fs::read_to_string(&opened).unwrap();
    assert!(
        uri.ends_with("Captura de tela de 2026-12-09 15-04-33.png") || uri.contains("Captura%20de%20tela"),
        "{uri}"
    );
    koemawm.run_until(&mut shell, "the Aviso gone", |k, _| k.avisos_when(0));

    // another, which the server may put in the place of the one before
    koemawm.state.tell_screenshot(&path);
    koemawm.run_until(&mut shell, "its Aviso again", |k, _| k.avisos_when(1));

    // one not saved: it says so, with no click to open anything
    koemawm.state.tell_screenshot("");
    koemawm.run_until(&mut shell, "the Aviso of the copy", |_, _| {
        let aviso = seen.screen().window("Koema Shell: Captura copiada");
        aviso
            .says("Não foi possível salvar o arquivo; a imagem está na área de transferência.")
            .then_some(())
    });
}

// The sign of a captured screen.

/// The Barra de Tarefas shows a sign while koemaWM says the screen is being captured, with its
/// tooltip, and it goes when koemaWM says the pictures stopped.
#[test]
fn the_taskbar_shows_a_sign_while_the_screen_is_captured() {
    let runtime_dir = runtime_dir("compartilhar");
    let seen = Seen::start("shell-compartilhar");
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let taskbar = || seen.screen().window("Barra de Tarefas do monitor headless-1");
    koemawm.run_until(&mut shell, "the taskbar", |_, _| {
        taskbar().find("button", "Ajustes rápidos").map(|_| ())
    });
    let sign = || {
        taskbar()
            .find("image", "A tela está sendo compartilhada")
            .is_some()
    };
    assert!(!sign(), "{}", taskbar().dump());

    koemawm.state.last_capture = Some(std::time::Instant::now());
    koemawm.run_until(&mut shell, "the sign", |_, _| sign().then_some(()));

    koemawm.state.last_capture = Some(std::time::Instant::now() - std::time::Duration::from_secs(10));
    koemawm.run_until(&mut shell, "the sign gone", |_, _| (!sign()).then_some(()));
}

// The window switcher.

const KEY_ALT: u32 = 56;
const KEY_CTRL: u32 = 29;
const KEY_TAB: u32 = 15;
const KEY_ESC: u32 = 1;
/// The window of the switcher, by the title it has.
const SWITCHER: &str = "Alternador de janelas";

/// koemaWM runs the switcher and the Shell draws what it tells: an entry for each window, with
/// its title, the one selected marked, taken down when koemaWM says it is over, by the modifier
/// let go or by Esc, with the pictures asked for while it is shown and none after. A tap that is
/// over before the delay draws nothing. (The order, the keys and the choice are koemaWM's own
/// test: `crates/koemawm/tests/window_switcher.rs`.)
#[test]
fn the_window_switcher_is_drawn_with_each_window_and_the_selected_one_and_goes_when_koemawm_says() {
    let runtime_dir = runtime_dir("alternador-de-janelas");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-alternador-de-janelas");
    let mut koemawm = Koemawm::new();
    let size = (1280, 720);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let _first = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Primeira");
    let first = koemawm.state.focused_window().expect("the first window");
    let _second = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", "Segunda");
    let second = koemawm.state.focused_window().expect("the second window");
    let _third = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Outro", "Terceira");
    let third = koemawm.state.focused_window().expect("the third window");
    assert!(first != second && second != third);

    // the pictures are taken where koemaWM's loop takes them, at each redraw check
    let mut screen = camera::Screen::new(&output);
    let mut until =
        |koemawm: &mut Koemawm, shell: &mut ShellSupervisor, what: &str, done: &dyn Fn(&Koemawm) -> bool| {
            let deadline = Instant::now() + TIMEOUT;
            loop {
                koemawm.turn(shell);
                screen.frame(&mut koemawm.state, false);
                if done(koemawm) {
                    return;
                }
                assert!(Instant::now() < deadline, "{what}: not within {TIMEOUT:?}");
                thread::sleep(Duration::from_millis(5));
            }
        };
    let switcher = || seen.screen().window(SWITCHER);
    let drawn = |k: &Koemawm| k.layers().iter().flatten().any(|name| name == "koema-switcher");
    // what is selected: the entries the screen reader says are chosen
    let chosen = || {
        let screen = switcher();
        let names: Vec<_> = screen
            .nodes()
            .iter()
            .filter(|node| node.chosen && !node.name.is_empty())
            .map(|node| node.name.clone())
            .collect();
        names
    };
    let key = |koemawm: &mut Koemawm, code: u32, state: KeyState| {
        let time = koemawm.time();
        koemawm.state.key(Keycode::new(code + 8), state, time);
    };
    let after = |koemawm: &mut Koemawm, code: u32| {
        key(koemawm, code, KeyState::Pressed);
        key(koemawm, code, KeyState::Released);
    };

    // a tap, over before it is drawn: the window before comes, and nothing is drawn
    for code in [KEY_ALT, KEY_CTRL, KEY_TAB] {
        key(&mut koemawm, code, KeyState::Pressed);
    }
    for code in [KEY_TAB, KEY_CTRL, KEY_ALT] {
        key(&mut koemawm, code, KeyState::Released);
    }
    assert_eq!(koemawm.state.focused_window(), Some(second.clone()));
    let wait = Instant::now() + Duration::from_millis(600);
    until(&mut koemawm, &mut shell, "a while", &|_| Instant::now() > wait);
    assert!(!drawn(&koemawm), "{:?}", koemawm.layers());
    assert!(switcher().nodes().is_empty());

    // held: it is drawn, with every window, the next one selected (the use order is third,
    // second, first after the tap: second, third, first)
    key(&mut koemawm, KEY_ALT, KeyState::Pressed);
    key(&mut koemawm, KEY_CTRL, KeyState::Pressed);
    after(&mut koemawm, KEY_TAB);
    until(&mut koemawm, &mut shell, "the switcher drawn", &drawn);
    until(&mut koemawm, &mut shell, "its entries", &|_| {
        let screen = switcher();
        ["Primeira", "Segunda", "Terceira"]
            .iter()
            .all(|title| screen.says(title))
    });
    until(&mut koemawm, &mut shell, "the next one selected", &|_| {
        chosen() == ["Terceira"]
    });
    // no click goes to it: its input region is empty
    until(&mut koemawm, &mut shell, "an empty input region", &|k| {
        let map = layer_map_for_output(&k.outputs[0]);
        let layer = map.layers().find(|l| l.namespace() == "koema-switcher");
        let input = layer.and_then(|layer| {
            with_states(layer.wl_surface(), |states| {
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                attributes.current().input_region.clone()
            })
        });
        input.is_some_and(|region| region.rects.is_empty())
    });
    // a picture of each, taken again and again while it is shown
    until(&mut koemawm, &mut shell, "a picture of each", &|k| {
        k.state.thumbnails_taken >= 3
    });
    let taken = koemawm.state.thumbnails_taken;
    until(&mut koemawm, &mut shell, "taken again", &|k| {
        k.state.thumbnails_taken >= taken + 3
    });
    // Tab moves the selection, Shift goes back
    after(&mut koemawm, KEY_TAB);
    until(&mut koemawm, &mut shell, "the second one selected", &|_| {
        chosen() == ["Primeira"]
    });
    key(&mut koemawm, 42, KeyState::Pressed);
    after(&mut koemawm, KEY_TAB);
    key(&mut koemawm, 42, KeyState::Released);
    until(&mut koemawm, &mut shell, "back to the first", &|_| {
        chosen() == ["Terceira"]
    });
    // the modifier let go: the window comes and the switcher goes
    key(&mut koemawm, KEY_CTRL, KeyState::Released);
    key(&mut koemawm, KEY_ALT, KeyState::Released);
    until(&mut koemawm, &mut shell, "the switcher gone", &|k| {
        !drawn(k) && switcher().nodes().is_empty()
    });
    assert_eq!(koemawm.state.focused_window(), Some(third.clone()));
    let taken = koemawm.state.thumbnails_taken;
    let wait = Instant::now() + Duration::from_millis(600);
    until(&mut koemawm, &mut shell, "a while", &|_| Instant::now() > wait);
    assert_eq!(
        koemawm.state.thumbnails_taken, taken,
        "no picture once it is gone"
    );

    // Esc: it goes and nothing changes
    key(&mut koemawm, KEY_ALT, KeyState::Pressed);
    key(&mut koemawm, KEY_CTRL, KeyState::Pressed);
    after(&mut koemawm, KEY_TAB);
    until(&mut koemawm, &mut shell, "the switcher again", &drawn);
    after(&mut koemawm, KEY_ESC);
    until(&mut koemawm, &mut shell, "the switcher gone by Esc", &|k| {
        !drawn(k)
    });
    key(&mut koemawm, KEY_CTRL, KeyState::Released);
    key(&mut koemawm, KEY_ALT, KeyState::Released);
    assert_eq!(koemawm.state.focused_window(), Some(third));
}

// The switcher's box fits the monitor and is centred.

/// With `count` windows on a 1280 x 800 monitor, the switcher's box is inside the monitor, clear
/// of the bars, and centred; with `KOEMA_PICTURES` set it is also saved as a picture.
fn the_switcher_box_fits(count: usize, tag: &str) {
    let runtime_dir = runtime_dir(&format!("alternador-cabe-{tag}"));
    pin(&runtime_dir, &[]);
    let seen = Seen::start(&format!("shell-alternador-cabe-{tag}"));
    let mut koemawm = Koemawm::new();
    let size = (1280, 800);
    let output = koemawm.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koemawm.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let title = |n: usize| match n {
        2 => format!("Janela {n} com um título comprido demais para caber"),
        _ => format!("Janela {n}"),
    };
    let _windows: Vec<_> = (0..count)
        .map(|n| {
            // one of them tall and narrow: its picture must not make its row taller
            TestWindow::open_sized(
                &mut koemawm,
                &mut shell,
                "org.koemaos.TestApp",
                &title(n),
                match n {
                    0 => (890, 550),
                    1 => (540, 700),
                    _ => (200, 150),
                },
            )
        })
        .collect();
    let mut screen = camera::Screen::new(&output);
    let mut camera = camera::Camera::new();
    let mut turn = |koemawm: &mut Koemawm, shell: &mut ShellSupervisor| {
        koemawm.turn(shell);
        screen.frame(&mut koemawm.state, false);
    };
    for code in [KEY_ALT, KEY_CTRL, KEY_TAB] {
        let time = koemawm.time();
        koemawm.state.key(Keycode::new(code + 8), KeyState::Pressed, time);
    }
    let geometry = |k: &Koemawm| {
        let map = layer_map_for_output(&k.outputs[0]);
        let layer = map.layers().find(|l| l.namespace() == "koema-switcher")?;
        let rect = map.layer_geometry(layer)?;
        Some((rect, map.non_exclusive_zone()))
    };
    // drawn, with every entry and settled (the same box for a while: of the clock, not of the
    // turns, each of which reads the whole tree and takes as long as the machine makes it)
    let deadline = Instant::now() + TIMEOUT;
    let mut last = None;
    let mut since = Instant::now();
    while last.is_none() || since.elapsed() < Duration::from_millis(750) {
        turn(&mut koemawm, &mut shell);
        let now = geometry(&koemawm).filter(|_| {
            let screen = seen.screen().window(SWITCHER);
            (0..count).all(|n| screen.says(&title(n)))
        });
        if now.is_none() || now != last {
            since = Instant::now();
        }
        last = now;
        assert!(Instant::now() < deadline, "the switcher not settled: {last:?}");
        thread::sleep(Duration::from_millis(5));
    }
    let (rect, zone) = last.unwrap();
    if let Some(camera) = camera.as_mut() {
        camera.take(&mut koemawm.state, &output, &format!("alt-tab-{count}-janelas"));
    }
    let (w, h) = size;
    eprintln!("switcher {rect:?} in {zone:?} of {w}x{h}");
    assert!(zone.contains_rect(rect), "{rect:?} is not inside {zone:?}");
    assert!(rect.size.w <= w && rect.size.h <= h);
    // centred in what the bars leave, to the pixel or one off
    let (x, y) = (rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
    let (cx, cy) = (zone.loc.x + zone.size.w / 2, zone.loc.y + zone.size.h / 2);
    assert!(
        (x - cx).abs() <= 1 && (y - cy).abs() <= 1,
        "{rect:?} not centred in {zone:?}"
    );
    // every row is as tall as a picture, its title and the padding, whatever the windows' shape
    let rows = (count as i32 + 3) / 4;
    if count <= 12 {
        assert!(
            rect.size.h <= rows * 206 + 36,
            "{rows} rows are taller than their entries: {rect:?}"
        );
    }
    if count <= 3 {
        assert!(
            rect.size.w < 900,
            "3 windows are not as wide as their content: {rect:?}"
        );
    }
    for code in [KEY_TAB, KEY_CTRL, KEY_ALT] {
        let time = koemawm.time();
        koemawm
            .state
            .key(Keycode::new(code + 8), KeyState::Released, time);
    }
}

#[test]
fn the_switcher_box_with_3_windows_is_as_wide_as_its_content_and_centred() {
    the_switcher_box_fits(3, "a");
}

#[test]
fn the_switcher_box_with_8_windows_fits_the_monitor_and_is_centred() {
    the_switcher_box_fits(8, "b");
}

#[test]
fn the_switcher_box_with_12_windows_fits_the_monitor_and_is_centred() {
    the_switcher_box_fits(12, "c");
}

#[test]
fn the_switcher_box_with_20_windows_is_never_taller_than_the_monitor() {
    the_switcher_box_fits(20, "d");
}

// What a notification says is not read aloud to a locked session.

const ORCA_SERVICE: &str = "org.gnome.Orca1.Service";

/// An Orca of the test's own on the bus at `address`, which only keeps what is presented to it:
/// no real Orca, speech or sound. It runs on a thread of its own, with its own main context.
fn fake_orca(
    address: String,
) -> (
    Arc<std::sync::Mutex<Vec<String>>>,
    Arc<std::sync::atomic::AtomicBool>,
    thread::JoinHandle<()>,
) {
    use std::sync::{Mutex, atomic::AtomicBool};
    const XML: &str = r#"<node><interface name="org.gnome.Orca1.Service">
        <method name="PresentMessage"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
    </interface></node>"#;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let handle = thread::spawn({
        let (heard, stop) = (heard.clone(), stop.clone());
        move || {
            use gio::prelude::*;
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let orca = gio::DBusConnection::for_address_sync(
                        &address,
                        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                        None,
                        None::<&gio::Cancellable>,
                    )
                    .unwrap();
                    orca.register_object(
                        "/org/gnome/Orca1/Service",
                        &gio::DBusNodeInfo::for_xml(XML).unwrap().interfaces()[0],
                    )
                    .method_call(move |_, _, _, _, _, arguments, invocation| {
                        heard
                            .lock()
                            .unwrap()
                            .push(arguments.child_value(0).str().unwrap().to_owned());
                        invocation.return_value(Some(&(true,).to_variant()));
                    })
                    .build()
                    .unwrap();
                    let _name = gio::bus_own_name_on_connection(
                        &orca,
                        ORCA_SERVICE,
                        gio::BusNameOwnerFlags::NONE,
                        |_, _| {},
                        |_, _| {},
                    );
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        while context.iteration(false) {}
                        thread::sleep(Duration::from_millis(5));
                    }
                })
                .unwrap();
        }
    });
    (heard, stop, handle)
}

/// An Aviso is said to Orca as it comes, and not once the session is locked: the one at the lock
/// screen may be anybody, and the room hears Orca.
#[test]
fn an_aviso_is_said_to_orca_and_not_while_the_session_is_locked() {
    const NAME: &str = "org.freedesktop.Notifications";
    let runtime_dir = runtime_dir("avisos-travado");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-avisos-travado");
    let probe = bus.connect();
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let seen = Seen::start("avisos-travado");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar, the shell and Orca answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, NAME).is_some() && owner(&probe, ORCA_SERVICE).is_some())
    });
    let said = |text: &str| heard.lock().unwrap().iter().any(|line| line.contains(text));

    notify(&bus, "aberta", 0, 1).join().unwrap();
    koemawm.run_until(&mut shell, "the Aviso said", |_, _| said("aberta").then_some(()));
    koemawm.run_until(&mut shell, "the first Aviso shown", |k, _| k.avisos_when(1));

    let mut screen = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Tela", "Tela");
    screen.lock_session(&mut koemawm, &mut shell);
    assert!(koemawm.state.is_locked());
    // the shell is told, and the Avisos that come now are not said, not even their app: the
    // second one is waited for until it is on screen, so that it was handled when we look
    koemawm.idle(&mut shell);
    notify(&bus, "travada", 0, 2).join().unwrap();
    koemawm.run_until(&mut shell, "the second Aviso shown", |k, _| k.avisos_when(2));
    koemawm.idle(&mut shell);
    let heard_all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(heard_all.len(), 1, "{heard_all:?}");
    assert!(heard_all[0].contains("aberta"), "{heard_all:?}");
}

/// The news that the session is locked may still be unread in the shell's socket when an Aviso
/// is handled (the main loop took the notification first): the Aviso is still not said. The shell
/// is stopped while the session locks and the Aviso is sent, so that both wait for it. Which of
/// the two the shell's loop takes first is not the test's to force: it pins the outcome.
#[test]
fn an_aviso_handled_before_the_lock_news_is_read_is_not_said() {
    const NAME: &str = "org.freedesktop.Notifications";
    let runtime_dir = runtime_dir("avisos-parado");
    pin(&runtime_dir, &[]);
    let bus = Bus::start("with-koemawm-avisos-parado");
    let probe = bus.connect();
    let (heard, stop, orca) = fake_orca(bus.address.clone());
    let mut koemawm = Koemawm::new();
    koemawm.add_monitor("1", (1280, 720));
    let seen = Seen::start("avisos-parado");
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the bar, the shell and Orca answering", |k, s| {
        k.bars_with_blur(s, 3)
            .filter(|_| owner(&probe, NAME).is_some() && owner(&probe, ORCA_SERVICE).is_some())
    });
    let mut screen = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.Tela", "Tela");
    let pid = Pid::from_raw(shell.pid().unwrap() as i32).unwrap();
    kill_process(pid, Signal::STOP).unwrap();
    screen.lock_session(&mut koemawm, &mut shell);
    assert!(koemawm.state.is_locked());
    let sent = notify(&bus, "travada", 0, 2);
    // (if the call reaches the bus after the shell goes on, the shell reads the socket first and
    // the Aviso is not said all the same)
    kill_process(pid, Signal::CONT).unwrap();
    sent.join().unwrap();
    koemawm.run_until(&mut shell, "the Aviso shown", |k, _| k.avisos_when(1));
    koemawm.idle(&mut shell);
    let heard_all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert!(heard_all.is_empty(), "{heard_all:?}");
}
