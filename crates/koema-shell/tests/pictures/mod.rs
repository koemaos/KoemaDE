//! Pictures of the real shell's Ilha on a headless Koema Comp, for a person to look at
//! what the accessibility tree does not show: colours, sizes, places. `#[ignore]`d, and nothing
//! is asserted on the pixels; run with the folder for the PNGs in `KOEMA_PICTURES` (the manual,
//! "Testes"). Each waits through the accessibility tree for what it pictures.

use super::*;
use crate::camera::Camera;

mod avisos;
mod barra;
mod battery_brightness;
pub(crate) mod calendar;
mod caps_lock;
mod captura;
pub(crate) mod glass;
mod ilha_cabe;
mod ilha_candidatos;
mod ilha_fabrica;
mod ilha_sem_titulo;
mod ilha_teclado;
mod ilha_vaos;
mod janela_230;
mod levels;
pub(crate) mod menu;
mod menu_contrast;
mod menu_loja;
mod menu_polish;
mod motion;
mod privacy;
mod refine;
mod switcher;
mod tema;
mod tiling;
mod timer;
mod usage;
mod volume_aparelho;
mod volume_panel;
mod weather;
mod widget_painels;

const SIZE: (i32, i32) = (1280, 720);

/// A Tema of the user's that knows only the Barra de Tarefas, 40 px high: the clock is a button of
/// two lines, which such a Tema sizes as it sizes the bar, or the bar is as high as the clock.
const SLIM_TASKBAR: &str = ".taskbar { min-height: 40px; }\n";

/// Chooses, in the `shell.toml` of `config`, the built-in Tema that is `scheme`, "dark" or
/// "light": the Tema is the only control of claro ou escuro.
pub(crate) fn choose_scheme(config: &std::path::Path, scheme: &str) {
    std::fs::write(config.join("shell.toml"), with_scheme(scheme, "")).unwrap();
}

/// `shell_toml` with the built-in Tema that is `scheme` put in front, unless it chooses a Tema
/// itself: a `shell.toml` written for the size or the alignment of the bar would otherwise go
/// back to Koema Escuro.
pub(crate) fn with_scheme(scheme: &str, shell_toml: &str) -> String {
    let tema = if scheme == "light" {
        "Koema Claro"
    } else {
        "Koema Escuro"
    };
    match shell_toml.contains("theme") {
        true => shell_toml.to_owned(),
        false => format!("theme = \"{tema}\"\n{shell_toml}"),
    }
}

impl KoemaComp {
    /// Once `ready`, a moment for the shell to draw it, then the first monitor's picture.
    fn picture(
        &mut self,
        shell: &mut ShellSupervisor,
        camera: &mut Camera,
        name: &str,
        mut ready: impl FnMut(&Self, &ShellSupervisor) -> bool,
    ) {
        self.run_until(shell, name, |k, s| ready(k, s).then_some(()));
        self.idle(shell);
        let output = self.outputs[0].clone();
        camera.take(&mut self.state, &output, name);
        eprintln!("{name}: the Ilha's bars {:?}", self.island_layout());
    }
}

/// A Painel opening and then closing in a Tema, as frames: `<name>-abre-<tema>-<ms>.png` for each
/// of `opening` (ms after it shows) and `<name>-fecha-<tema>-<ms>.png` for each of `closing` (ms
/// after it is told to go), each the part of the monitor `part_of` gives, in `folder`; `<ms>` has
/// three digits. Each frame is what the compositor draws at that instant of the animations'
/// clock, which is held still, and not a photograph in real time. `open` and `close` do what a
/// person does, and `ready` says the Painel's content is drawn, which is waited for before the
/// frames, so that they show all of it. `shown_at` is when it opens on the clock.
#[allow(clippy::too_many_arguments)]
fn painel_in_motion(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    screen: &mut camera::Screen,
    size: (i32, i32),
    (folder, name, tema): (&std::path::Path, &str, &str),
    shown_at: Duration,
    (opening, closing): (&[u64], &[u64]),
    part_of: impl Fn(&KoemaComp, &ShellSupervisor, &Panel) -> Rectangle<i32, Logical>,
    open: impl FnOnce(&mut KoemaComp, &mut ShellSupervisor),
    close: impl FnOnce(&mut KoemaComp, &mut ShellSupervisor),
    mut ready: impl FnMut(&KoemaComp, &ShellSupervisor) -> bool,
) {
    koema_comp.state.clock = animation::Clock::Fixed(shown_at);
    screen.frame(&mut koema_comp.state, true);
    open(koema_comp, shell);
    let panel = koema_comp.run_until(shell, "the Painel's first buffer", |k, s| {
        k.origin_when_shown(s)?;
        k.panels(s).pop()
    });
    koema_comp.run_until(shell, "its content", |k, s| ready(k, s).then_some(()));
    koema_comp.idle(shell);
    let part = part_of(koema_comp, shell, &panel);
    let save = |koema_comp: &mut KoemaComp, screen: &mut camera::Screen, what: &str, at: Duration, t: u64| {
        koema_comp.state.clock = animation::Clock::Fixed(at + Duration::from_millis(t));
        let frame = screen.frame(&mut koema_comp.state, false);
        let image = crop(&frame, size.0, part);
        camera::save(
            &folder.join(format!("{name}-{what}-{tema}-{t:03}.png")),
            (part.size.w, part.size.h),
            &image,
        );
        image
    };
    for &t in opening {
        save(koema_comp, screen, "abre", shown_at, t);
    }
    // at rest, so that the closing starts from the Painel whole
    koema_comp.state.clock = animation::Clock::Fixed(shown_at + Duration::from_millis(1000));
    koema_comp.idle(shell);
    screen.frame(&mut koema_comp.state, false);
    let hidden_at = shown_at + Duration::from_millis(2000);
    koema_comp.state.clock = animation::Clock::Fixed(hidden_at);
    close(koema_comp, shell);
    koema_comp.run_until(shell, "the Painel closed", |k, s| k.no_panel(s, None));
    let mut last = Vec::new();
    for &t in closing {
        last = save(koema_comp, screen, "fecha", hidden_at, t);
    }
    koema_comp.state.clock = animation::Clock::Fixed(hidden_at + Duration::from_millis(400));
    let settled = screen.frame(&mut koema_comp.state, false);
    // the closing is recorded to its end: the last frame is the one where nothing of the Painel
    // is left, the same as long after it
    if let Some(end) = closing.last() {
        assert!(
            last == crop(&settled, size.0, part),
            "{name}-fecha-{tema}: the last frame ({end} ms) still has something of the Painel"
        );
    }
    koema_comp.turn(shell);
}

/// What of the environment of process `pid` says where it is: never the user's display, bus,
/// sound or configuration.
fn environment(pid: u32) -> String {
    let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
    let vars: Vec<_> = (environ.split(|&b| b == 0))
        .map(String::from_utf8_lossy)
        .filter(|var| {
            [
                "WAYLAND_DISPLAY",
                "DISPLAY",
                "DBUS_SESSION_BUS_ADDRESS",
                "PULSE_SERVER",
                "XDG_CONFIG_HOME",
                "HOME",
            ]
            .iter()
            .any(|name| var.starts_with(&format!("{name}=")))
        })
        .map(|var| var.into_owned())
        .collect();
    assert!(
        !vars
            .iter()
            .any(|var| var.starts_with("WAYLAND_DISPLAY=") || var.starts_with("DISPLAY=")),
        "{vars:?}"
    );
    vars.join(" ")
}

/// The real shell on a monitor of [`SIZE`] with the default Ilha (no `island.toml`), Áreas, a
/// window, two layouts, a sound output and a player; each Widget then changed in turn.
#[test]
#[ignore]
fn pictures_of_the_default_ilha_and_its_widgets() {
    use fake_player::{FakePlayer, State, song};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::remove_file(config.join("island.toml")).unwrap();
    std::fs::write(
        config.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n[workspaces]\ninitial = 3\n",
    )
    .unwrap();
    let sound = private_sound::Sound::start("runtime-fotos", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "65%"]);
    // not the name of Seen's bus, whose folder it would take
    let bus = Bus::start("fotos-sessao");
    let player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        State {
            can_go_previous: false,
            ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
        },
    );
    let seen = Seen::start("fotos");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    assert_eq!(koema_comp.state.config_errors, vec![]);
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    eprintln!("shell: {}", environment(shell.pid().unwrap()));

    let title = "Relatório trimestral";
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp
        .state
        .space
        .map_element(window.clone(), (440, 240), false);
    app.sync(&mut koema_comp, &mut shell);
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let volume = |tooltip: &str| {
        (bar().find("button", "Volume")).is_some_and(|button| seen.description(button) == tooltip)
    };
    let song = "Águas de Março – Elis Regina, Tom Jobim";
    let everything = |_: &KoemaComp, _: &ShellSupervisor| {
        let bar = bar();
        bar.all("toggle button").len() == 3
            // the title of the window is not in the factory Ilha, which would repeat its title bar
            && !bar.says(title)
            && bar.find("label", song).is_some()
            && bar.find("button", "br").is_some()
            && volume("Volume: 65%")
    };
    koema_comp.picture(&mut shell, &mut camera, "ilha-padrao-escuro", everything);
    choose_scheme(&config, "light");
    koema_comp.state.load_config(&config);
    koema_comp.idle(&mut shell);
    koema_comp.picture(&mut shell, &mut camera, "ilha-padrao-claro", everything);
    choose_scheme(&config, "dark");
    koema_comp.state.load_config(&config);
    // a Tema of the user's that knows only the taskbar: the Ilha in its fallback style
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(themes.join("mine.css"), SLIM_TASKBAR).unwrap();
    std::fs::write(config.join("shell.toml"), "theme = \"mine.css\"\n").unwrap();
    koema_comp.run_until(&mut shell, "the taskbar of the user's Tema", |k, s| {
        k.bars(s)[0]
            .as_ref()
            .is_some_and(|bar| bar.geometry.size.h == 40)
            .then_some(())
    });
    koema_comp.picture(&mut shell, &mut camera, "ilha-padrao-tema-sem-ilha", everything);
    std::fs::remove_file(config.join("shell.toml")).unwrap();
    koema_comp.run_until(&mut shell, "Koema Escuro again", |k, s| k.bars_with_blur(s, 3));
    koema_comp.idle(&mut shell);

    // each Widget in another state, one at a time, in Koema Escuro
    player.set(|state| state.status = "Paused");
    koema_comp.picture(&mut shell, &mut camera, "midia-pausada", |_, _| {
        bar().find("button", "Continuar").is_some()
    });
    sound.pactl(&["set-sink-mute", "saida", "1"]);
    koema_comp.picture(&mut shell, &mut camera, "volume-mudo", |_, _| {
        volume("Volume: 65%, mudo")
    });
    seen.click(bar().find("button", "br").unwrap());
    koema_comp.picture(&mut shell, &mut camera, "layout-us", |_, _| {
        bar().find("button", "us").is_some()
    });
    seen.click(bar().find("toggle button", "Área de Trabalho 3").unwrap());
    koema_comp.picture(&mut shell, &mut camera, "areas-terceira-ativa", |_, _| {
        (bar().find("toggle button", "Área de Trabalho 3")).is_some_and(|area| area.chosen)
    });
    player.quit();
    koema_comp.picture(&mut shell, &mut camera, "midia-sem-tocador", |_, _| {
        bar().find("label", song).is_none()
    });
    drop(sound);
    koema_comp.picture(&mut shell, &mut camera, "volume-sem-saida", |_, _| {
        volume("Nenhuma saída de som")
    });
    // the same in Koema Claro and in the fallback style
    choose_scheme(&config, "light");
    koema_comp.state.load_config(&config);
    koema_comp.idle(&mut shell);
    koema_comp.picture(&mut shell, &mut camera, "volume-sem-saida-claro", |_, _| {
        volume("Nenhuma saída de som")
    });
    // a Tema says it is light itself now
    std::fs::write(
        themes.join("mine.css"),
        format!("* {{\n  -koema-color-scheme: light;\n}}\n{SLIM_TASKBAR}"),
    )
    .unwrap();
    std::fs::write(config.join("shell.toml"), "theme = \"mine.css\"\n").unwrap();
    koema_comp.run_until(&mut shell, "the taskbar of the user's Tema", |k, s| {
        k.bars(s)[0]
            .as_ref()
            .is_some_and(|bar| bar.geometry.size.h == 40)
            .then_some(())
    });
    koema_comp.picture(
        &mut shell,
        &mut camera,
        "volume-sem-saida-tema-sem-ilha",
        |_, _| volume("Nenhuma saída de som"),
    );
}

/// The bars themselves: as wide as their Widgets and as the monitor, two bars, one with nothing
/// to show over a window, and a Tema of the user's that does not style the Ilha.
#[test]
#[ignore]
fn pictures_of_the_ilhas_bars() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-barras");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("shell.toml"), "clock = \"24h\"\n").unwrap();
    std::fs::write(
        config.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n",
    )
    .unwrap();
    let main = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\"]\nright = [\"keyboard_layout\", \"clock\"]\n";
    island(&runtime_dir, main);
    let seen = Seen::start("fotos-barras");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let title = "Planilha de custos";
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp
        .state
        .space
        .map_element(window.clone(), (440, 240), false);
    app.sync(&mut koema_comp, &mut shell);
    let says = |name: &str, text: &str| island_window(&seen.screen(), name, "headless-1").says(text);
    let widths = |k: &KoemaComp, s: &ShellSupervisor, count: usize| -> Option<Vec<i32>> {
        let bars = k.islands_each(s, &[count])?;
        Some(bars[0].iter().map(|bar| bar.geometry.size.w).collect())
    };

    koema_comp.picture(&mut shell, &mut camera, "largura-conteudo", |k, s| {
        says("main", "br") && says("main", title) && widths(k, s, 1).is_some()
    });
    let full = main.replace("name = \"main\"\n", "name = \"main\"\nwidth = \"full\"\n");
    island(&runtime_dir, &full);
    koema_comp.picture(&mut shell, &mut camera, "largura-inteira", |k, s| {
        widths(k, s, 1).is_some_and(|w| w[0] > SIZE.0 / 2)
    });
    let second = "\n[[bar]]\nname = \"segunda\"\ncenter = [\"workspaces\", \"clock\"]\n";
    island(&runtime_dir, &format!("{main}{second}"));
    koema_comp.picture(&mut shell, &mut camera, "duas-barras", |k, s| {
        widths(k, s, 2).is_some() && says("segunda", "1")
    });

    // nothing to show: no player on a bus that leads nowhere; the window at the top of the room
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    koema_comp.run_until(&mut shell, "one bar, not drawn", |k, s| {
        k.islands(s, 1).filter(|bars| bars[0][0].blur.is_none())
    });
    koema_comp.idle(&mut shell);
    let room = koema_comp.state.usable_area(&output);
    koema_comp
        .state
        .space
        .map_element(window.clone(), room.loc, false);
    koema_comp.picture(&mut shell, &mut camera, "zonas-vazias", |_, _| true);
    eprintln!("zonas-vazias: the room {room:?}, the window at its top left");
    koema_comp.state.space.map_element(window, (440, 240), false);

    // a Tema of the user's that knows only the taskbar: the Ilha in its fallback style
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(themes.join("mine.css"), SLIM_TASKBAR).unwrap();
    std::fs::write(
        config.join("shell.toml"),
        "clock = \"24h\"\ntheme = \"mine.css\"\n",
    )
    .unwrap();
    island(&runtime_dir, main);
    koema_comp.run_until(&mut shell, "the taskbar of the user's Tema", |k, s| {
        k.bars(s)[0]
            .as_ref()
            .is_some_and(|bar| bar.geometry.size.h == 40)
            .then_some(())
    });
    koema_comp.picture(&mut shell, &mut camera, "tema-sem-ilha", |k, s| {
        says("main", "br") && says("main", title) && widths(k, s, 1).is_some()
    });
}

/// A player the test started, killed with the test if it fails first.
struct Player(std::process::Child);
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The MPRIS names on the bus of `probe`.
fn players(probe: &gio::DBusConnection) -> Vec<String> {
    let reply = (probe.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    ))
    .unwrap();
    let (names,): (Vec<String>,) = reply.get().unwrap();
    names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .collect()
}

/// What the player `name` says it does: Playing, Paused or Stopped.
fn playback_status(probe: &gio::DBusConnection, name: &str) -> String {
    use glib::variant::ToVariant;
    let reply = (probe.call_sync(
        Some(name),
        "/org/mpris/MediaPlayer2",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&("org.mpris.MediaPlayer2.Player", "PlaybackStatus").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    ))
    .unwrap();
    let value = reply.child_value(0).as_variant().unwrap();
    value.get::<String>().unwrap()
}

/// Runs ffmpeg with `args`, which must make a file.
fn ffmpeg(args: &[&str]) {
    let made = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-y"])
        .args(args)
        .status()
        .expect("ffmpeg is installed");
    assert!(made.success(), "ffmpeg {args:?}");
}

/// A real mpv on a private bus with two songs: the first's title on the media Widget, the
/// Widget's buttons pausing it, going on and skipping to the second, and the Widget gone when mpv
/// quits. mpv speaks MPRIS through its `mpris.so` script.
#[test]
#[ignore]
fn pictures_of_the_media_widget_with_a_real_mpv() {
    use std::process::{Command, Stdio};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-mpv");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    // ten minutes of silence each, with the metadata the Widget shows
    let songs = [
        ("silencio.ogg", "Silêncio de teste"),
        ("segunda.ogg", "Segunda faixa de teste"),
    ];
    for (file, title) in songs {
        let file = runtime_dir.join(file);
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=stereo",
            "-t",
            "600",
            "-metadata",
            &format!("title={title}"),
            "-metadata",
            "artist=Koema",
            file.to_str().unwrap(),
        ]);
    }
    let bus = Bus::start("fotos-mpv-sessao");
    let home = runtime_dir.join("mpv");
    std::fs::create_dir_all(&home).unwrap();
    // only the private bus and folders: no sound (--ao=null), no window (--vo=null), no config
    let mpv = Player(
        Command::new("mpv")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", &runtime_dir)
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .args([
                "--no-config",
                "--script=/usr/lib/mpv-mpris/mpris.so",
                "--no-video",
            ])
            .args(["--vo=null", "--ao=null", "--no-terminal"])
            .args(songs.map(|(file, _)| runtime_dir.join(file)))
            .stdin(Stdio::null())
            .spawn()
            .expect("mpv is installed"),
    );
    eprintln!("mpv: {}", environment(mpv.0.id()));
    let probe = bus.connect();
    let seen = Seen::start("fotos-mpv");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let player = koema_comp.run_until(&mut shell, "mpv on the bus", |_, _| players(&probe).pop());
    assert_eq!(
        players(&probe),
        std::slice::from_ref(&player),
        "one mpv, one MPRIS name"
    );
    let status = |name: &str| playback_status(&probe, name);
    eprintln!("mpv on the private bus as {player}, {}", status(&player));
    let bar = || island_window(&seen.screen(), "main", "headless-1");

    koema_comp.picture(&mut shell, &mut camera, "mpv-tocando", |_, _| {
        bar().find("label", "Silêncio de teste – Koema").is_some() && bar().find("button", "Pausar").is_some()
    });
    eprintln!("shell: {}", environment(shell.pid().unwrap()));
    seen.click(bar().find("button", "Pausar").unwrap());
    koema_comp.run_until(&mut shell, "mpv paused", |_, _| {
        (status(&player) == "Paused").then_some(())
    });
    eprintln!("after the Widget's Pausar, mpv says {}", status(&player));
    koema_comp.picture(&mut shell, &mut camera, "mpv-pausado", |_, _| {
        bar().find("button", "Continuar").is_some()
    });
    seen.click(bar().find("button", "Continuar").unwrap());
    koema_comp.run_until(&mut shell, "mpv playing", |_, _| {
        (status(&player) == "Playing").then_some(())
    });
    eprintln!("after the Widget's Continuar, mpv says {}", status(&player));
    seen.click(bar().find("button", "Próxima").unwrap());
    koema_comp.picture(&mut shell, &mut camera, "mpv-proxima", |_, _| {
        bar().find("label", "Segunda faixa de teste – Koema").is_some()
    });
    eprintln!("after the Widget's Próxima, mpv says {}", status(&player));

    // mpv asked to quit over MPRIS, as a person closing it
    let quit = probe.call_sync(
        Some(&player),
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2",
        "Quit",
        None,
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    );
    let mut mpv = mpv;
    let mut exited = None;
    koema_comp.run_until(&mut shell, "mpv ended", |_, _| {
        exited = exited.or_else(|| mpv.0.try_wait().unwrap());
        exited
    });
    eprintln!(
        "Quit over MPRIS: {:?}; mpv ended with {exited:?}",
        quit.map(|_| ())
    );
    koema_comp.picture(&mut shell, &mut camera, "mpv-fechado", |k, s| {
        bar().all("button").is_empty() && k.islands(s, 1).is_some_and(|bars| bars[0][0].blur.is_none())
    });
}

/// A real Firefox, headless, on a private bus, playing a video with sound from a local page: its
/// title on the media Widget, the Widget's button pausing the video, and the Widget gone when
/// Firefox closes. Firefox speaks MPRIS only for audible media, so its sound goes to ALSA's null
/// device (with PulseAudio unreachable it does not register at all).
#[test]
#[ignore]
fn pictures_of_the_media_widget_with_a_real_firefox() {
    use gio::prelude::FileExt;
    use std::process::{Command, Stdio};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-firefox");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"media\"]\n");
    let home = runtime_dir.join("firefox");
    let profile = home.join("profile");
    std::fs::create_dir_all(&profile).unwrap();
    // a minute of a test picture with a tone, played in a loop by a page that names it
    let video = home.join("video.webm");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x240:rate=15",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000",
        "-t",
        "60",
        "-c:v",
        "libvpx-vp9",
        "-deadline",
        "realtime",
        "-c:a",
        "libopus",
        video.to_str().unwrap(),
    ]);
    let page = home.join("video.html");
    std::fs::write(
        &page,
        "<!doctype html><meta charset=\"utf-8\"><title>Vídeo de teste do Koema</title>\n\
         <video src=\"video.webm\" autoplay loop></video>\n\
         <script>navigator.mediaSession.metadata = new MediaMetadata({ title: \"Vídeo de teste do Koema\", artist: \"Koema\" });</script>\n",
    )
    .unwrap();
    // autoplay with sound allowed, the media keys (Firefox's MPRIS) on, nothing from the network
    std::fs::write(
        profile.join("user.js"),
        [
            "media.autoplay.default\", 0",
            "media.autoplay.blocking_policy\", 0",
            "media.hardwaremediakeys.enabled\", true",
            "media.cubeb.backend\", \"alsa\"",
            "network.proxy.type\", 1",
            "network.proxy.http\", \"127.0.0.1\"",
            "network.proxy.http_port\", 9",
            "network.proxy.ssl\", \"127.0.0.1\"",
            "network.proxy.ssl_port\", 9",
            "network.dns.disabled\", true",
            "app.update.enabled\", false",
            "datareporting.policy.dataSubmissionEnabled\", false",
            "toolkit.telemetry.enabled\", false",
            "browser.shell.checkDefaultBrowser\", false",
        ]
        .map(|pref| format!("user_pref(\"{pref});\n"))
        .concat(),
    )
    .unwrap();
    // ALSA's whole configuration: every sound to the null device, never a sound card
    let alsa = home.join("asound.conf");
    std::fs::write(
        &alsa,
        "pcm.!default { type null }\nctl.!default { type hw card 99 }\n",
    )
    .unwrap();
    let run = home.join("run");
    std::fs::DirBuilder::new().mode(0o700).create(&run).unwrap();
    let bus = Bus::start("fotos-firefox-sessao");
    // only the private bus and folders: no display (headless), no sound card, no profile of the
    // user's
    let firefox = Player(
        Command::new("firefox")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", &run)
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env("PULSE_SERVER", format!("unix:{}", run.join("no-pulse").display()))
            .env("ALSA_CONFIG_PATH", &alsa)
            .env("MOZ_HEADLESS", "1")
            .args(["--headless", "--no-remote", "--profile"])
            .arg(&profile)
            .arg(gio::File::for_path(&page).uri())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            // what it says, for when it does not come
            .stderr(std::fs::File::create(home.join("firefox.log")).unwrap())
            .spawn()
            .expect("firefox is installed"),
    );
    eprintln!("firefox: {}", environment(firefox.0.id()));
    let probe = bus.connect();
    let seen = Seen::start("fotos-firefox");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let player = koema_comp.run_until(&mut shell, "firefox on the bus", |_, _| players(&probe).pop());
    let status = |name: &str| playback_status(&probe, name);
    eprintln!("firefox on the private bus as {player}, {}", status(&player));
    let bar = || island_window(&seen.screen(), "main", "headless-1");

    koema_comp.picture(&mut shell, &mut camera, "firefox-tocando", |_, _| {
        bar().find("label", "Vídeo de teste do Koema – Koema").is_some()
            && bar().find("button", "Pausar").is_some()
    });
    eprintln!("shell: {}", environment(shell.pid().unwrap()));
    seen.click(bar().find("button", "Pausar").unwrap());
    koema_comp.run_until(&mut shell, "the video paused", |_, _| {
        (status(&player) == "Paused").then_some(())
    });
    eprintln!("after the Widget's Pausar, firefox says {}", status(&player));
    koema_comp.picture(&mut shell, &mut camera, "firefox-pausado", |_, _| {
        bar().find("button", "Continuar").is_some()
    });
    seen.click(bar().find("button", "Continuar").unwrap());
    koema_comp.run_until(&mut shell, "the video playing", |_, _| {
        (status(&player) == "Playing").then_some(())
    });
    eprintln!("after the Widget's Continuar, firefox says {}", status(&player));

    // Firefox closed, as a person closing it: its name leaves the bus
    drop(firefox);
    koema_comp.run_until(&mut shell, "firefox gone from the bus", |_, _| {
        players(&probe).is_empty().then_some(())
    });
    koema_comp.picture(&mut shell, &mut camera, "firefox-fechado", |k, s| {
        bar().all("button").is_empty() && k.islands(s, 1).is_some_and(|bars| bars[0][0].blur.is_none())
    });
}

/// The volume Widget against a private sound server: changed from outside with pactl, then by a
/// click of the middle button and the wheel through Koema Comp's pointer, each read back with pactl.
#[test]
#[ignore]
fn pictures_of_the_volume_against_a_private_sound_server() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-volume");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
    let sound =
        private_sound::Sound::start("runtime-fotos-volume", &["saida"]).expect("a private sound server");
    let pactl = |args: &[&str]| {
        let out = sound.pactl(args);
        eprintln!("pactl {}: {}", args.join(" "), out.trim());
        out
    };
    pactl(&["set-sink-volume", "saida", "50%"]);
    let seen = Seen::start("fotos-volume");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let widget = |tooltip: &str| {
        (island_window(&seen.screen(), "main", "headless-1").find("button", "Volume"))
            .is_some_and(|button| seen.description(button) == tooltip)
    };

    koema_comp.picture(&mut shell, &mut camera, "volume-50", |_, _| widget("Volume: 50%"));
    eprintln!("shell: {}", environment(shell.pid().unwrap()));
    pactl(&["set-sink-volume", "saida", "20%"]);
    koema_comp.picture(&mut shell, &mut camera, "volume-20-de-fora", |_, _| {
        widget("Volume: 20%")
    });
    let geometry = koema_comp.islands(&shell, 1).unwrap()[0][0].geometry;
    let centre = geometry.loc.to_f64() + geometry.size.to_f64().downscale(2.0).to_point();
    koema_comp.press_and_release_button(centre.into(), BTN_MIDDLE);
    koema_comp.run_until(&mut shell, "muted on the server", |_, _| {
        sound
            .pactl(&["get-sink-mute", "saida"])
            .contains("yes")
            .then_some(())
    });
    pactl(&["get-sink-mute", "saida"]);
    koema_comp.picture(&mut shell, &mut camera, "volume-clique-mudo", |_, _| {
        widget("Volume: 20%, mudo")
    });
    koema_comp.press_and_release_button(centre.into(), BTN_MIDDLE);
    koema_comp.run_until(&mut shell, "unmuted on the server", |_, _| {
        sound
            .pactl(&["get-sink-mute", "saida"])
            .contains("no")
            .then_some(())
    });
    pactl(&["get-sink-mute", "saida"]);
    // the wheel up twice (up is negative): 5% a step
    for _ in 0..2 {
        let time = koema_comp.time();
        koema_comp.state.pointer_motion(centre, time);
        let frame = (AxisFrame::new(time).source(AxisSource::Wheel))
            .value(Axis::Vertical, -15.0)
            .v120(Axis::Vertical, -120);
        koema_comp.state.pointer_axis(frame);
        koema_comp.idle(&mut shell);
    }
    koema_comp.run_until(&mut shell, "30% on the server", |_, _| {
        sound
            .pactl(&["get-sink-volume", "saida"])
            .contains(" 30% ")
            .then_some(())
    });
    pactl(&["get-sink-volume", "saida"]);
    koema_comp.picture(&mut shell, &mut camera, "volume-roda-30", |_, _| {
        widget("Volume: 30%")
    });
    // its tooltip, shown from off the Ilha, and none once the pointer leaves again
    let bar = koema_comp.islands(&shell, 1).unwrap();
    let surface = &bar[0][0].surface;
    let tooltips = |count| {
        move |_: &KoemaComp, _: &ShellSupervisor| PopupManager::popups_for_surface(surface).count() == count
    };
    for at in [(900.0, 400.0), centre.into()] {
        let time = koema_comp.time();
        koema_comp.state.pointer_motion(at.into(), time);
    }
    koema_comp.picture(&mut shell, &mut camera, "volume-dica", tooltips(1));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((900.0, 400.0).into(), time);
    koema_comp.picture(&mut shell, &mut camera, "volume-dica-fechada", tooltips(0));
}

/// Three Avisos (one of them urgent) over a wallpaper and a window, in each
/// of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_avisos_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-avisos");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let bus = Bus::start("fotos-avisos");
    let probe = bus.connect();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), None);
    koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
        k.wallpapers_over(s, &[SIZE])
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let _app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", "Janela");
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (900, 420), false);
    let picture = concat!(env!("CARGO_MANIFEST_DIR"), "/themes/koema-escuro-start.svg").to_owned();
    notify_as(&bus, 0, picture, "Cópia terminada", 0, 1);
    koema_comp.run_until(&mut shell, "the first", |k, _| k.avisos_when(1));
    notify(
        &bus,
        "Um título comprido, que não cabe numa linha só e continua na de baixo",
        0,
        1,
    );
    koema_comp.run_until(&mut shell, "the second", |k, _| k.avisos_when(2));
    notify_with_actions(&bus, "Bateria em 5%");
    for (name, scheme, image) in [
        ("avisos-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("avisos-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ] {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, |k, _| k.avisos_when(3).is_some());
    }
}

/// The Shell's own aviso de atualizações (its words and icon, posted as the
/// Shell posts it) in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_aviso_de_atualizacoes_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-aviso-atualizacoes");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let bus = Bus::start("fotos-aviso-atualizacoes");
    let probe = bus.connect();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), None);
    koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
        k.wallpapers_over(s, &[SIZE])
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let app = bus.connect();
    let posted = thread::spawn(move || {
        use glib::variant::ToVariant;
        let (summary, body) = koema_shell::updates::notice_texts(2);
        let hints: std::collections::HashMap<&str, glib::Variant> = std::collections::HashMap::new();
        let args = (
            "Koema Shell",
            0u32,
            koema_shell::updates::notice::ICON,
            summary,
            body,
            vec!["default", "Ver atualizações"],
            hints,
            // stays on screen for both pictures
            0i32,
        );
        app.call_sync(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            Some(&args.to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
        )
        .unwrap();
    });
    koema_comp.run_until(&mut shell, "the aviso", |k, _| k.avisos_when(1));
    posted.join().unwrap();
    for (name, scheme, image) in [
        (
            "aviso-atualizacoes-escuro",
            "dark",
            "koema-plumagem-escuro-3840x2160.png",
        ),
        (
            "aviso-atualizacoes-claro",
            "light",
            "koema-plumagem-claro-3840x2160.png",
        ),
    ] {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, |k, _| k.avisos_when(1).is_some());
    }
}

/// The Shell's own aviso de disco ligado (its words and icon, posted as the
/// Shell posts it, with Abrir and Ejetar) in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_aviso_de_disco_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-aviso-disco");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let bus = Bus::start("fotos-aviso-disco");
    let probe = bus.connect();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), None);
    koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
        k.wallpapers_over(s, &[SIZE])
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let app = bus.connect();
    let posted = thread::spawn(move || {
        use glib::variant::ToVariant;
        let (summary, body) = koema_shell::disks::notice_texts("FOTOS DA VIAGEM", false);
        let hints: std::collections::HashMap<&str, glib::Variant> = std::collections::HashMap::new();
        let args = (
            "Koema Shell",
            0u32,
            koema_shell::disks::ICON,
            summary,
            body,
            vec!["abrir", "Abrir", "ejetar", "Ejetar"],
            hints,
            // stays on screen for both pictures
            0i32,
        );
        app.call_sync(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            Some(&args.to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
        )
        .unwrap();
        // the buttons go with the app that sent them: kept until the pictures are taken
        app
    });
    koema_comp.run_until(&mut shell, "the aviso", |k, _| k.avisos_when(1));
    let _app = posted.join().unwrap();
    for (name, scheme, image) in [
        (
            "aviso-disco-escuro",
            "dark",
            "koema-plumagem-escuro-3840x2160.png",
        ),
        ("aviso-disco-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ] {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, |k, _| k.avisos_when(1).is_some());
    }
}

/// The calendar Painel with an empty Histórico and with three Notificações
/// (one with a picture, one urgent with buttons), in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_calendar_painel_with_the_historico_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-historico");
    pin(&runtime_dir, &[]);
    // the Ilha's two Widgets of the Notificações too, by the clock
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"notifications\", \"do_not_disturb\", \"calendar\", \"clock\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let bus = Bus::start("fotos-historico");
    let probe = bus.connect();
    let seen = Seen::start("fotos-historico");
    // the calendar of the other pictures, on the same Monday, in Portuguese
    let data = std::env::temp_dir().join(format!("koema-fotos-historico-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(data.join("koema")).unwrap();
    std::fs::write(data.join("koema/calendar.ics"), calendar::calendar()).unwrap();
    let environment = [
        format!("KOEMA_CALENDAR_NOW={}", calendar::NOW),
        "LC_ALL=pt_BR.UTF-8".to_owned(),
        "TZ=America/Sao_Paulo".to_owned(),
        format!("XDG_DATA_HOME={}", data.display()),
    ];
    let command: Vec<&str> = environment
        .iter()
        .map(String::as_str)
        .chain([env!("CARGO_BIN_EXE_koema-shell")])
        .collect();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the shell answering", |k, s| {
        k.wallpapers_over(s, &[SIZE])
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let clock = (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0);
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let temas = [
        ("historico-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("historico-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for state in ["vazio", "cheio"] {
        if state == "cheio" {
            let picture = concat!(env!("CARGO_MANIFEST_DIR"), "/themes/koema-escuro-start.svg").to_owned();
            notify_as(&bus, 0, picture, "Cópia terminada", 0, 1);
            koema_comp.run_until(&mut shell, "the first", |k, _| k.avisos_when(1));
            notify(
                &bus,
                "Um título comprido, que não cabe numa linha só e continua na de baixo",
                0,
                1,
            );
            koema_comp.run_until(&mut shell, "the second", |k, _| k.avisos_when(2));
            notify_with_actions(&bus, "Bateria em 5%");
            koema_comp.run_until(&mut shell, "the third", |k, _| k.avisos_when(3));
        }
        let turned_on = state == "cheio";
        for (name, scheme, image) in temas {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            koema_comp.idle(&mut shell);
            koema_comp.press_and_release(clock);
            if turned_on && scheme == "dark" {
                // the Não perturbe on, in one of the two pictures of the full Histórico
                koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
                let switch = koema_comp.run_until(&mut shell, "its switch", |_, _| {
                    (seen.screen().window("Calendário do monitor headless-1"))
                        .find("switch", "Não perturbe")
                        .cloned()
                });
                seen.click(&switch);
                koema_comp.idle(&mut shell);
            }
            koema_comp.picture(&mut shell, &mut camera, &format!("{name}-{state}"), open);
            koema_comp.type_key(1); // Esc
            koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
            if turned_on {
                // the same Painel from the Widget of the Ilha, under it: the highest it gets
                let widget = koema_comp.run_until(&mut shell, "the Widget", |_, _| {
                    island_window(&seen.screen(), "main", "headless-1")
                        .find("button", "Calendário")
                        .cloned()
                });
                seen.click(&widget);
                koema_comp.picture(&mut shell, &mut camera, &format!("{name}-{state}-ilha"), open);
                koema_comp.type_key(1); // Esc
                koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
            }
            if turned_on && scheme == "dark" {
                // the text at 1,5, which is the Painel at its highest: by the clock and by the Widget
                choose_scheme(&config, scheme);
                std::fs::write(
                    config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n\n[accessibility]\ntext_scale = 1.5\n",
                        wallpapers.join(image).display()
                    ),
                )
                .unwrap();
                koema_comp.state.load_config(&config);
                koema_comp.idle(&mut shell);
                koema_comp.press_and_release(clock);
                koema_comp.picture(
                    &mut shell,
                    &mut camera,
                    &format!("{name}-{state}-texto-grande"),
                    open,
                );
                koema_comp.type_key(1); // Esc
                koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
                let widget = koema_comp.run_until(&mut shell, "the Widget", |_, _| {
                    island_window(&seen.screen(), "main", "headless-1")
                        .find("button", "Calendário")
                        .cloned()
                });
                seen.click(&widget);
                koema_comp.picture(
                    &mut shell,
                    &mut camera,
                    &format!("{name}-{state}-texto-grande-ilha"),
                    open,
                );
                koema_comp.type_key(1); // Esc
                koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
            }
        }
    }
}

/// The Ajustes rápidos open from the bar's button, with the volume at 60%,
/// in each of the two Temas, and muted in the dark one.
#[test]
#[ignore]
fn pictures_of_the_ajustes_rapidos_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-ajustes");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let sound =
        private_sound::Sound::start("runtime-fotos-ajustes", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "60%"]);
    let seen = Seen::start("fotos-ajustes");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let temas = [
        ("ajustes-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("ajustes-claro", "light", "koema-plumagem-claro-3840x2160.png"),
        (
            "ajustes-escuro-mudo",
            "dark",
            "koema-plumagem-escuro-3840x2160.png",
        ),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        sound.pactl(&[
            "set-sink-mute",
            "saida",
            if name.ends_with("mudo") { "1" } else { "0" },
        ]);
        let button = koema_comp.run_until(&mut shell, "the bar's button", |_, _| {
            seen.screen().find("button", "Ajustes rápidos").cloned()
        });
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    }
}

/// The strip that shows the desktop, at the right end of the bar, in each of
/// the two Temas, alone and with the pointer on it.
#[test]
#[ignore]
fn pictures_of_the_show_desktop_strip_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-faixa");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let seen = Seen::start("fotos-faixa");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let temas = [
        ("faixa-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("faixa-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let strip = |_: &KoemaComp, _: &ShellSupervisor| {
            seen.screen()
                .find("button", "Mostrar a área de trabalho")
                .is_some()
        };
        let time = koema_comp.time();
        koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
        koema_comp.picture(&mut shell, &mut camera, name, strip);
        let corner = (f64::from(SIZE.0 - 2), f64::from(SIZE.1 - 20));
        koema_comp.state.pointer_motion(corner.into(), time);
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, &format!("{name}-ponteiro"), strip);
    }
}

/// The bar's alternador de Áreas de Trabalho with three Áreas, the second
/// one shown, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_bars_alternador_in_both_temas() {
    const NEW_AREA: [u32; 3] = [56, 29, 32]; // Alt + Ctrl + D
    const PREVIOUS_AREA: [u32; 3] = [56, 29, 105]; // Alt + Ctrl + Left
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-alternador");
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let seen = Seen::start("fotos-alternador");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koema_comp.chord(&NEW_AREA);
    koema_comp.chord(&NEW_AREA);
    koema_comp.chord(&PREVIOUS_AREA);
    let temas = [
        ("alternador-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("alternador-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, |_, _| {
            let bar = seen.screen().window("Barra de Tarefas do monitor headless-1");
            let entries = bar.all("toggle button");
            entries.iter().map(|e| e.chosen).collect::<Vec<_>>() == [false, true, false]
        });
    }
}

/// The prévia de janela of an app with two windows, one orange and one green,
/// in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_previa_de_janela_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-previa");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let mut orange = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Relatório de vendas",
    );
    orange.paint(&mut koema_comp, &mut shell, [0, 128, 255, 255]);
    let mut green = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Um título comprido demais para caber",
    );
    green.paint(&mut koema_comp, &mut shell, [0, 200, 0, 255]);
    let icon = (f64::from(SIZE.0) / 2.0 + ICON, f64::from(SIZE.1 - 24));
    let temas = [
        ("previa-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("previa-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        let time = koema_comp.time();
        koema_comp.state.pointer_motion((300.0, 300.0).into(), time);
        koema_comp.run_until(&mut shell, "no preview", |k, s| {
            (k.bar_menus(s) == 0).then_some(())
        });
        let time = koema_comp.time();
        koema_comp.state.pointer_motion(icon.into(), time);
        koema_comp.run_until(&mut shell, "the preview", |k, s| {
            (k.bar_menus(s) == 1).then_some(())
        });
        // the pictures are taken at Koema Comp's redraw checks, which here are the camera's
        let taken = koema_comp.state.thumbnails_taken;
        let deadline = Instant::now() + TIMEOUT;
        while koema_comp.state.thumbnails_taken < taken + 4 {
            assert!(Instant::now() < deadline, "the pictures of the windows");
            koema_comp.turn(&mut shell);
            camera.take(&mut koema_comp.state, &output, name);
        }
        // live: painted anew with the preview open, the second Tema's picture shows the new colour
        if scheme == "light" {
            orange.paint(&mut koema_comp, &mut shell, [255, 0, 255, 255]);
            let taken = koema_comp.state.thumbnails_taken;
            while koema_comp.state.thumbnails_taken < taken + 4 {
                assert!(Instant::now() < deadline, "the pictures of the windows, again");
                koema_comp.turn(&mut shell);
                camera.take(&mut koema_comp.state, &output, name);
            }
        }
        // over the first window's entry, for its X to show
        let time = koema_comp.time();
        koema_comp
            .state
            .pointer_motion((icon.0 - 130.0, icon.1 - 120.0).into(), time);
        koema_comp.idle(&mut shell);
        camera.take(&mut koema_comp.state, &output, name);
    }
}

/// The bar in each alignment and size, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_bars_alignments_and_sizes_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-alinhamento");
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let temas = [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (tema, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        for (size, height) in [("small", 44), ("medium", 52), ("large", 64)] {
            for alignment in ["center", "left"] {
                let toml = format!("taskbar_size = \"{size}\"\ntaskbar_alignment = \"{alignment}\"\n");
                std::fs::write(config.join("shell.toml"), with_scheme(scheme, &toml)).unwrap();
                koema_comp.idle(&mut shell);
                let name = format!("barra-{tema}-{size}-{alignment}");
                koema_comp.picture(&mut shell, &mut camera, &name, |k, s| {
                    k.bars(s)
                        .pop()
                        .flatten()
                        .is_some_and(|bar| bar.geometry.size.h == height)
                });
            }
        }
    }
}

/// The alternador with twelve Áreas de Trabalho, on a small bar.
#[test]
#[ignore]
fn pictures_of_the_alternador_with_twelve_areas() {
    const NEW_AREA: [u32; 3] = [56, 29, 32]; // Alt + Ctrl + D
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-alternador-doze");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("shell.toml"), "taskbar_size = \"small\"\n").unwrap();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    for _ in 0..11 {
        koema_comp.chord(&NEW_AREA);
    }
    koema_comp.idle(&mut shell);
    koema_comp.idle(&mut shell);
    koema_comp.picture(&mut shell, &mut camera, "alternador-doze", |_, _| true);
}

/// More apps than the bar holds: forty windows of forty apps on a small bar,
/// centred and at the left, to see what becomes of the icons that do not fit.
#[test]
#[ignore]
fn pictures_of_a_bar_with_more_apps_than_it_holds() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-barra-cheia");
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    let config = runtime_dir.join("config/koema");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let _windows: Vec<_> = (0..40)
        .map(|n| {
            TestWindow::open(
                &mut koema_comp,
                &mut shell,
                &format!("org.koemaos.App{n}"),
                &format!("Janela {n}"),
            )
        })
        .collect();
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
    for alignment in ["center", "left"] {
        let toml = format!("taskbar_size = \"small\"\ntaskbar_alignment = \"{alignment}\"\n");
        std::fs::write(config.join("shell.toml"), toml).unwrap();
        koema_comp.idle(&mut shell);
        koema_comp.idle(&mut shell);
        let name = format!("barra-cheia-{alignment}");
        koema_comp.picture(&mut shell, &mut camera, &name, |k, s| {
            eprintln!(
                "BARS {alignment}: {:?}",
                k.bars(s).iter().flatten().map(|b| b.geometry).collect::<Vec<_>>()
            );
            true
        });
    }
}

/// The Ajustes rápidos opened from the Ilha's button, below it, in each of
/// the two Temas.
#[test]
#[ignore]
fn pictures_of_a_painel_opened_from_the_ilha_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-painel-da-ilha");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let sound = private_sound::Sound::start("runtime-fotos-painel-da-ilha", &["saida"])
        .expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "35%"]);
    let seen = Seen::start("fotos-painel-da-ilha");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let temas = [
        (
            "painel-da-ilha-escuro",
            "dark",
            "koema-plumagem-escuro-3840x2160.png",
        ),
        (
            "painel-da-ilha-claro",
            "light",
            "koema-plumagem-claro-3840x2160.png",
        ),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's button", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    }
}

/// The Bluetooth's row of the Ajustes rápidos against a fake BlueZ, with a
/// device connected, one not and an error, and the Ilha's Widget, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_bluetooth_in_both_temas() {
    use crate::private_bluez::{Bluez, Connect, device};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-bluetooth");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"clock\", \"bluetooth\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let system = Bus::system(&runtime_dir);
    let devices = vec![
        device("Fone de ouvido", "audio-headset", true, true),
        device("Teclado", "input-keyboard", true, false),
        device("Caixa de som da sala", "audio-speakers", true, false),
    ];
    let bluez = Bluez::start(&system.address, Some("on"), devices);
    bluez.script.lock().unwrap().connect = Connect::Fails("br-connection-page-timeout");
    let seen = Seen::start("fotos-bluetooth");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let temas = [
        ("bluetooth-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("bluetooth-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's Widget", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
        let teclado = koema_comp.run_until(&mut shell, "the devices", |_, _| {
            painel().find("button", "Teclado").cloned()
        });
        seen.click(&teclado);
        koema_comp.run_until(&mut shell, "the error", |_, _| {
            painel()
                .says("Não foi possível conectar a Teclado. Deixe-o ligado e perto, e tente de novo.")
                .then_some(())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    }
    // off, and without the service
    bluez.set_power_state("off");
    koema_comp.run_until(&mut shell, "off on the Ilha", |_, _| {
        (island_window(&seen.screen(), "main", "headless-1"))
            .find("button", "Bluetooth")
            .filter(|button| seen.description(button) == "Bluetooth: Desligado")
            .map(|_| ())
    });
    let button = (island_window(&seen.screen(), "main", "headless-1"))
        .find("button", "Ajustes rápidos")
        .cloned()
        .expect("the Ilha's button of the Ajustes rápidos");
    koema_comp.idle(&mut shell);
    seen.click(&button);
    koema_comp.run_until(&mut shell, "the Painel, off", |k, s| k.panel_with_the_keyboard(s));
    koema_comp.run_until(&mut shell, "off", |_, _| {
        let painel = seen.screen().window("Ajustes rápidos do monitor headless-1");
        painel.says("Desligado").then_some(())
    });
    koema_comp.idle(&mut shell);
    koema_comp.picture(&mut shell, &mut camera, "bluetooth-desligado", open);
    bluez.service.quit();
    koema_comp.run_until(&mut shell, "absent", |_, _| {
        let painel = seen.screen().window("Ajustes rápidos do monitor headless-1");
        painel
            .says("O serviço de Bluetooth não está rodando")
            .then_some(())
    });
    koema_comp.idle(&mut shell);
    koema_comp.picture(&mut shell, &mut camera, "bluetooth-ausente", open);
}

/// The Wi-Fi's row of the Ajustes rápidos against a fake NetworkManager,
/// with a network in use, ones with and without a password, one that takes no click and an
/// error, and the Ilha's Widget, in each of the two Temas; then a street full of networks.
#[test]
#[ignore]
fn pictures_of_the_wifi_in_both_temas() {
    use crate::private_nm::{Connect, Nm, ap};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-wifi");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"clock\", \"network\", \"bluetooth\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let system = Bus::system(&runtime_dir);
    let aps = vec![
        ap(b"Casa", 88, true),
        ap("Café da esquina".as_bytes(), 62, false),
        ap(b"Vizinho", 45, true),
        ap(b"Longe", 12, true),
    ];
    let saved: &[(&[u8], bool)] = &[(b"Casa", true), (b"Longe", true)];
    let nm = Nm::start(&system.address, Some(true), false, aps, saved);
    let seen = Seen::start("fotos-wifi");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let on_the_ilha = || {
        let bar = island_window(&seen.screen(), "main", "headless-1");
        bar.find("button", "Ajustes rápidos").cloned()
    };
    let temas = [
        ("wifi-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("wifi-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's Widget", |_, _| on_the_ilha());
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        // connected to one, and another that failed
        nm.script.lock().unwrap().connect = Connect::Works;
        let casa = koema_comp.run_until(&mut shell, "the networks", |_, _| {
            painel()
                .find("button", "Casa")
                .filter(|button| button.sensitive)
                .cloned()
        });
        if seen.description(&casa) != "Conectada. com senha" {
            seen.click(&casa);
        }
        koema_comp.run_until(&mut shell, "connected", |_, _| {
            painel().says("Conectado a Casa").then_some(())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        // A new network asked its password, in the row
        let field = || {
            let painel = painel();
            let entry =
                (painel.nodes().iter()).find(|node| node.name == "Senha de Vizinho" && node.role != "label");
            entry.cloned()
        };
        let new = painel()
            .find("button", "Vizinho")
            .cloned()
            .expect("the new network");
        seen.click(&new);
        koema_comp.run_until(&mut shell, "the field", |_, _| {
            field().filter(|entry| entry.focused)
        });
        koema_comp.type_text("umasenha");
        koema_comp.run_until(&mut shell, "typed", |_, _| {
            painel()
                .find("button", "Conectar")
                .filter(|button| button.sensitive)
                .map(|_| ())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, &format!("{name}-senha"), open);
        koema_comp.type_key(1); // Esc: the field
        koema_comp.run_until(&mut shell, "the field closed", |_, _| {
            field().is_none().then_some(())
        });
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        koema_comp.idle(&mut shell);
    }
    // a street full of networks: the list scrolls
    for n in 0..30 {
        nm.add_ap(100 + n, ap(format!("Rede {n:02}").as_bytes(), 40, n % 3 != 0));
    }
    let button = koema_comp.run_until(&mut shell, "the Ilha's Widget", |_, _| on_the_ilha());
    koema_comp.idle(&mut shell);
    seen.click(&button);
    koema_comp.run_until(&mut shell, "the Painel, full", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koema_comp.run_until(&mut shell, "the many networks", |_, _| {
        painel().find("button", "Rede 29").map(|_| ())
    });
    koema_comp.idle(&mut shell);
    koema_comp.picture(&mut shell, &mut camera, "wifi-muitas", open);
}

/// The power menu at the foot of the Ajustes rápidos against a fake logind,
/// and the question it asks before powering off, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_power_menu_in_both_temas() {
    use crate::private_logind::Logind;
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-energia");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"clock\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    logind.script.lock().unwrap().can_reboot = "challenge";
    let seen = Seen::start("fotos-energia");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let temas = [
        ("energia-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("energia-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's Widget", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        let off = koema_comp.run_until(&mut shell, "the power menu", |_, _| {
            painel()
                .find("button", "Desligar")
                .filter(|button| button.sensitive)
                .cloned()
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        seen.click(&off);
        koema_comp.run_until(&mut shell, "the question", |_, _| {
            painel()
                .find("button", "Cancelar")
                .filter(|button| button.focused)
                .map(|_| ())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, &format!("{name}-pergunta"), open);
        koema_comp.type_key(1); // Esc: the question
        koema_comp.run_until(&mut shell, "the question gone", |_, _| {
            painel().find("button", "Cancelar").is_none().then_some(())
        });
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        koema_comp.idle(&mut shell);
    }
}

/// The brightness's row of the Ajustes rápidos with a folder of backlights
/// of the test's own and a fake logind, live and after a refusal, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_brightness_in_both_temas() {
    use crate::private_logind::Logind;
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-brilho");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"clock\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let device = runtime_dir.join("backlight/intel_backlight");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("type"), "raw\n").unwrap();
    std::fs::write(device.join("max_brightness"), "400\n").unwrap();
    std::fs::write(device.join("brightness"), "260\n").unwrap();
    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    logind.script.lock().unwrap().backlights = Some(runtime_dir.join("backlight"));
    let seen = Seen::start("fotos-brilho");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let slider = || painel().find("slider", "Brilho").cloned();
    let temas = [
        ("brilho-escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("brilho-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        logind.script.lock().unwrap().in_foreground = true;
        let button = koema_comp.run_until(&mut shell, "the Ilha's Widget", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.run_until(&mut shell, "the brightness, live", |_, _| {
            slider().filter(|slider| slider.sensitive).map(|_| ())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        // another session in front: the change is refused
        logind.script.lock().unwrap().in_foreground = false;
        for _ in 0..12 {
            if slider().is_some_and(|slider| slider.focused) {
                break;
            }
            koema_comp.type_key(15); // Tab
            koema_comp.idle(&mut shell);
        }
        koema_comp.type_key(106); // the right arrow
        koema_comp.run_until(&mut shell, "refused", |_, _| {
            slider().filter(|slider| !slider.sensitive).map(|_| ())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, &format!("{name}-recusado"), open);
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        koema_comp.idle(&mut shell);
    }
}

/// The brightness of two external monitors, read through a fake `ddcutil`,
/// each row with its monitor's name, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_monitors_brightness_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-brilho-cabo");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"clock\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let ddc = runtime_dir.join("ddcutil");
    std::fs::create_dir_all(&ddc).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_ddcutil.sh");
    std::os::unix::fs::symlink(script, ddc.join("ddcutil")).unwrap();
    let block = |n: u32, bus: u32, connector: &str, model: &str| {
        format!(
            "Display {n}\n   I2C bus:          /dev/i2c-{bus}\n   DRM connector:    card1-{connector}\n   Monitor:          ACM:{model}:SN{n}\n\n"
        )
    };
    std::fs::write(
        ddc.join("detect"),
        block(1, 5, "DP-1", "Tela Grande 27") + &block(2, 12, "HDMI-A-1", "Tela de Lado"),
    )
    .unwrap();
    std::fs::write(ddc.join("bus-5"), "70\n").unwrap();
    std::fs::write(ddc.join("bus-12"), "35\n").unwrap();
    let seen = Seen::start("fotos-brilho-cabo");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let painel = || seen.screen().window("Ajustes rápidos do monitor headless-1");
    let temas = [
        (
            "brilho-cabo-escuro",
            "dark",
            "koema-plumagem-escuro-3840x2160.png",
        ),
        ("brilho-cabo-claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's Widget", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.run_until(&mut shell, "the two monitors", |_, _| {
            painel().find("slider", "Brilho de Tela de Lado").map(|_| ())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, name, open);
        koema_comp.type_key(1); // Esc
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        koema_comp.idle(&mut shell);
    }
}

/// The bar from the keyboard, in each of the two Temas: the focus outline on
/// the app's icon, on the Menu Iniciar button, and in the prévia de janela opened with Up; then,
/// the keyboard given back, a click on the clock, which must show no outline on the bar.
#[test]
#[ignore]
fn pictures_of_the_bar_from_the_keyboard_in_both_temas() {
    const KEY_ESC: u32 = 1;
    const KEY_UP: u32 = 103;
    const KEY_LEFT: u32 = 105;
    const KEY_RIGHT: u32 = 106;
    const ALT_B: &[u32] = &[56, 48];
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-barra-pelo-teclado");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let mut first = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Relatório de vendas",
    );
    first.paint(&mut koema_comp, &mut shell, [0, 128, 255, 255]);
    let mut second = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", "Planilha");
    second.paint(&mut koema_comp, &mut shell, [0, 200, 0, 255]);
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((300.0, 300.0).into(), time);
    let settle = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
        let until = Instant::now() + Duration::from_millis(500);
        koema_comp.run_until(shell, "a while", |_, _| (Instant::now() > until).then_some(()));
    };
    let temas = [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ];
    for (name, scheme, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        settle(&mut koema_comp, &mut shell);
        koema_comp.chord(ALT_B);
        koema_comp.run_until(&mut shell, "the bar has the keyboard", |k, s| {
            k.taskbar_with_the_keyboard(s)
        });
        settle(&mut koema_comp, &mut shell);
        camera.take(&mut koema_comp.state, &output, &format!("teclado-icone-{name}"));
        koema_comp.type_key(KEY_LEFT);
        settle(&mut koema_comp, &mut shell);
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("teclado-menu-iniciar-{name}"),
        );
        koema_comp.type_key(KEY_RIGHT);
        koema_comp.type_key(KEY_UP);
        koema_comp.run_until(&mut shell, "the preview", |k, s| {
            (k.bar_popups(s).len() == 1).then_some(())
        });
        settle(&mut koema_comp, &mut shell);
        camera.take(&mut koema_comp.state, &output, &format!("teclado-previa-{name}"));
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the preview closed", |k, s| {
            k.bar_popups(s)
                .is_empty()
                .then(|| k.taskbar_with_the_keyboard(s))
                .flatten()
        });
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the keyboard given back", |k, s| {
            k.taskbar_with_the_keyboard(s).is_none().then_some(())
        });
        // the clock, at the bar's right end, before the strip
        koema_comp.press_and_release((f64::from(SIZE.0) - 40.0, f64::from(SIZE.1 - 24)));
        koema_comp.run_until(&mut shell, "the calendar", |k, s| k.panel_with_the_keyboard(s));
        settle(&mut koema_comp, &mut shell);
        camera.take(&mut koema_comp.state, &output, &format!("teclado-clique-{name}"));
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the calendar closed", |k, s| {
            k.panels(s).is_empty().then_some(())
        });
    }
}

/// The indicator of the volume, brightness and microphone keys over a
/// wallpaper and a window, in each of the two Temas.
#[test]
#[ignore]
fn pictures_of_the_indicator_of_the_media_keys_in_both_temas() {
    use private_logind::Logind;
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-teclas");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let Some(sound) =
        private_sound::Sound::start_with_microphones("runtime-fotos-teclas", &["saida"], &["mic"])
    else {
        return;
    };
    sound.set_default_source("mic");
    sound.pactl(&["set-sink-volume", "saida", "60%"]);
    let system = Bus::system(&runtime_dir);
    let logind = Logind::start(&system.address);
    let backlights = runtime_dir.join("backlight");
    logind.script.lock().unwrap().backlights = Some(backlights.clone());
    let device = backlights.join("intel_backlight");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("type"), "raw\n").unwrap();
    std::fs::write(device.join("max_brightness"), "400\n").unwrap();
    std::fs::write(device.join("brightness"), "240\n").unwrap();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let _app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", "Janela");
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (400, 200), false);
    let output = koema_comp.outputs[0].clone();
    let shown = |k: &KoemaComp| k.layers().iter().flatten().any(|name| name == "koema-osd");
    let turns = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, millis: u64| {
        let until = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < until {
            koema_comp.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    };

    for (scheme, image) in [
        ("escuro", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "koema-plumagem-claro-3840x2160.png"),
    ] {
        choose_scheme(&config, if scheme == "escuro" { "dark" } else { "light" });
        let appearance = format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display());
        std::fs::write(config.join("appearance.toml"), appearance).unwrap();
        koema_comp.state.load_config(&config);
        turns(&mut koema_comp, &mut shell, 1000);
        for (name, key) in [
            ("volume", KEY_VOLUME_UP),
            ("brilho", KEY_BRIGHTNESS_UP),
            ("microfone", KEY_MIC_MUTE),
        ] {
            // the shell may not have read the server yet: pressed again till the indicator shows
            let mut tries = 0;
            while !shown(&koema_comp) {
                koema_comp.type_key(key);
                turns(&mut koema_comp, &mut shell, 1000);
                tries += 1;
                assert!(tries < 30, "the indicator for {name}");
            }
            // a moment to draw it, short of the time it stays
            turns(&mut koema_comp, &mut shell, 400);
            camera.take(&mut koema_comp.state, &output, &format!("teclas-{name}-{scheme}"));
            while shown(&koema_comp) {
                turns(&mut koema_comp, &mut shell, 100);
            }
        }
    }

    // a Tema written before the indicator existed: it still has a background and legible text
    std::fs::create_dir_all(config.join("themes")).unwrap();
    std::fs::write(
        config.join("themes/minimo.css"),
        ".taskbar { min-height: 40px; }\n",
    )
    .unwrap();
    std::fs::write(
        config.join("shell.toml"),
        "theme = \"minimo.css\"\nworkspace_switcher = false\n",
    )
    .unwrap();
    turns(&mut koema_comp, &mut shell, 3000);
    let mut tries = 0;
    while !shown(&koema_comp) {
        koema_comp.type_key(KEY_VOLUME_DOWN);
        turns(&mut koema_comp, &mut shell, 1000);
        tries += 1;
        assert!(tries < 30, "the indicator under a Tema without it");
    }
    turns(&mut koema_comp, &mut shell, 400);
    camera.take(&mut koema_comp.state, &output, "teclas-volume-tema-sem-osd");
}
