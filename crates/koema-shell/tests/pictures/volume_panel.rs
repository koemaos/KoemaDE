//! The Painel do volume, which the Ilha's volume Widget opens, against a private sound server, in
//! both built-in Temas over the light and the dark Plumagem: with an output, a microphone and
//! three programs playing; with no program; with no output; with the list of outputs shut and
//! open; with the list of programs scrolled to its top, its middle and its end; with two devices
//! of one description; with the keyboard on a slider and the pointer dragging one. The scenes made
//! for the Painel's finish are also taken at the lower level of quality, with the text at 1,5 and
//! in alto contraste.

use super::*;
use koema_config::koema_comp::Level;

/// What a scene has playing, and what it does before the picture.
struct Scene {
    name: &'static str,
    sinks: &'static [&'static str],
    sources: &'static [&'static str],
    /// Programs that play: their name and their icon.
    apps: &'static [(&'static str, &'static str)],
    /// What a person does in the Painel before the picture is taken.
    opens: Opens,
    /// Whether it is also taken at the lower level of quality, with the text at 1,5 and in alto
    /// contraste.
    variants: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Opens {
    /// The Painel as it opens.
    Plain,
    /// The list of outputs opened.
    TheList,
    /// The keyboard on the output's slider.
    TheSlider,
    /// The pointer on the output's slider.
    TheKnob,
    /// The output and the first program muted.
    Muted,
    /// The list of programs scrolled by this many notches of the wheel, at rest.
    Scrolled(u32),
    /// The list of programs scrolled, the picture taken while the scroll bar is still there.
    Scrolling,
    /// The output's slider held by the pointer, which has just moved it.
    Dragging,
}

/// Seven programs, more than the list of programs shows at once.
const SEVEN: &[(&str, &str)] = &[
    ("Firefox", "firefox"),
    ("mpv", "mpv"),
    (
        "Jogo com um nome bem comprido que nao cabe na linha do Painel",
        "wine",
    ),
    ("Discord", "discord"),
    ("Steam", "steam"),
    ("Spotify", "spotify"),
    ("Telegram", "telegram"),
];

const SCENES: [Scene; 15] = [
    Scene {
        name: "mouse-no-controle",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv"), ("Discord", "discord")],
        opens: Opens::TheKnob,
        variants: false,
    },
    Scene {
        name: "mudo",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv"), ("Discord", "discord")],
        opens: Opens::Muted,
        variants: false,
    },
    Scene {
        name: "muitos-aplicativos",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[
            ("Firefox", "firefox"),
            ("mpv", "mpv"),
            (
                "Jogo com um nome bem comprido que nao cabe na linha do Painel",
                "wine",
            ),
            ("Discord", "discord"),
            ("Steam", "steam"),
        ],
        opens: Opens::Plain,
        variants: false,
    },
    Scene {
        name: "completo",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv"), ("Discord", "discord")],
        opens: Opens::Plain,
        variants: false,
    },
    Scene {
        name: "sem-aplicativos",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[],
        opens: Opens::Plain,
        variants: false,
    },
    Scene {
        name: "sem-saida",
        sinks: &[],
        sources: &["microfone|Microfone interno"],
        apps: &[],
        opens: Opens::Plain,
        variants: false,
    },
    Scene {
        name: "lista-aberta",
        sinks: &[
            "alto-falantes|Alto-falantes internos",
            "fones|Fones de ouvido (Bluetooth)",
            "hdmi|HDMI / DisplayPort",
        ],
        sources: &["microfone|Microfone interno", "webcam|Webcam C920"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv")],
        opens: Opens::TheList,
        variants: true,
    },
    Scene {
        name: "foco-no-controle",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv"), ("Discord", "discord")],
        opens: Opens::TheSlider,
        variants: false,
    },
    // the list of programs, at the top, in the middle and at the end of what it scrolls
    Scene {
        name: "rolagem-topo",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: SEVEN,
        opens: Opens::Plain,
        variants: true,
    },
    Scene {
        name: "rolagem-meio",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: SEVEN,
        opens: Opens::Scrolled(2),
        variants: true,
    },
    Scene {
        name: "rolagem-fim",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: SEVEN,
        opens: Opens::Scrolled(12),
        variants: true,
    },
    Scene {
        name: "rolando",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: SEVEN,
        opens: Opens::Scrolling,
        variants: false,
    },
    // the list of outputs shut (the outputs open and half way are the scene "lista-aberta" and
    // `pictures_of_the_list_of_outputs_half_way`)
    Scene {
        name: "lista-fechada",
        sinks: &[
            "alto-falantes|Alto-falantes internos",
            "fones|Fones de ouvido (Bluetooth)",
            "hdmi|HDMI / DisplayPort",
        ],
        sources: &["microfone|Microfone interno", "webcam|Webcam C920"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv")],
        opens: Opens::Plain,
        variants: true,
    },
    // two outputs and two microphones of one description, told apart by their cards
    Scene {
        name: "gemeos",
        sinks: &[
            "alto-falantes-a|Alto-falantes internos|Placa A",
            "alto-falantes-b|Alto-falantes internos|Placa B",
            "fones|Fones de ouvido (Bluetooth)",
        ],
        sources: &[
            "microfone-a|Microfone interno|Placa A",
            "microfone-b|Microfone interno|Placa B",
        ],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv")],
        opens: Opens::TheList,
        variants: true,
    },
    Scene {
        name: "arrastando",
        sinks: &["alto-falantes|Alto-falantes internos"],
        sources: &["microfone|Microfone interno"],
        apps: &[("Firefox", "firefox"), ("mpv", "mpv"), ("Discord", "discord")],
        opens: Opens::Dragging,
        variants: true,
    },
];

/// The Temas over the Plumagens: the name of the Tema, its scheme, the Plumagem's name and its image.
const COMBINATIONS: [(&str, &str, &str, &str); 4] = [
    (
        "escuro",
        "dark",
        "plumagem-clara",
        "koema-plumagem-claro-3840x2160.png",
    ),
    (
        "escuro",
        "dark",
        "plumagem-escura",
        "koema-plumagem-escuro-3840x2160.png",
    ),
    (
        "claro",
        "light",
        "plumagem-clara",
        "koema-plumagem-claro-3840x2160.png",
    ),
    (
        "claro",
        "light",
        "plumagem-escura",
        "koema-plumagem-escuro-3840x2160.png",
    ),
];

/// The ways a picture of a scene with `variants` is taken besides the usual: the lower level of
/// quality, as in a machine with no video acceleration, the text at 1,5 and the alto contraste.
/// The last two only on the Plumagem the Tema is made for.
const VARIANTS: [(&str, &str, Level); 4] = [
    ("", "", Level::High),
    ("-nivel-baixo", "", Level::Low),
    ("-texto-grande", "text_scale = 1.5\n", Level::High),
    ("-alto-contraste", "high_contrast = true\n", Level::High),
];

/// A turn of the wheel over a slider of the list of programs: 48 px of the list.
fn notch(koema_comp: &mut KoemaComp) {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let time = koema_comp.time();
    let notch = AxisFrame::new(time)
        .source(AxisSource::Wheel)
        .value(Axis::Vertical, 15.0)
        .v120(Axis::Vertical, 120);
    koema_comp.state.pointer_axis(notch);
}

/// Koema Comp running for `time`, the shell answering its frames.
fn run_for(koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until {
        koema_comp.turn(shell);
        thread::sleep(Duration::from_millis(5)); // pacing only
    }
}

#[test]
#[ignore]
fn pictures_of_the_painel_do_volume_in_both_temas() {
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    let Some(mut camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    // the scene named in KOEMA_SCENE alone, to look at one while it is being drawn
    let only = std::env::var("KOEMA_SCENE").ok();
    for scene in SCENES
        .iter()
        .filter(|scene| only.as_deref().is_none_or(|only| only == scene.name))
    {
        let runtime_dir = runtime_dir(&format!("fotos-volume-{}", scene.name));
        let Some(mut sound) = private_sound::Sound::start_with_microphones(
            &format!("runtime-fotos-volume-{}", scene.name),
            scene.sinks,
            scene.sources,
        ) else {
            return;
        };
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
        );
        let config = runtime_dir.join("config/koema");
        let sink = scene.sinks.first().map(|sink| sink.split('|').next().unwrap());
        if let Some(sink) = sink {
            sound.pactl(&["set-sink-volume", sink, "65%"]);
            // the session manager's part
            sound.set_default(sink);
        }
        let source = scene
            .sources
            .first()
            .map(|source| source.split('|').next().unwrap());
        if let Some(source) = source {
            sound.pactl(&["set-source-volume", source, "40%"]);
            sound.set_default_source(source);
        }
        let volumes = [80, 35, 100, 55, 20, 70, 45];
        let seen = Seen::start(&format!("fotos-volume-{}", scene.name));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        let painel = || seen.screen().window("Volume do monitor headless-1");
        let widget = || {
            island_window(&seen.screen(), "main", "headless-1")
                .find("button", "Volume")
                .cloned()
        };
        let ready = |_: &KoemaComp, _: &ShellSupervisor| {
            let painel = painel();
            // the first two: a long name is cut in the slider's name, and the rest may be scrolled out of sight
            let apps = (scene.apps.iter().take(2))
                .all(|(name, _)| painel.find("slider", &format!("Volume de {name}")).is_some());
            let device = sink.is_none() || painel.all("slider").len() >= 2;
            (apps && device && painel.says("Aplicativos")).then_some(())
        };
        let variants: &[(&str, &str, Level)] = if scene.variants { &VARIANTS } else { &VARIANTS[..1] };
        for (tema, scheme, background, image) in COMBINATIONS {
            for (variant, accessibility, level) in variants {
                // the text at 1,5 and the alto contraste only on the Plumagem of the Tema's own scheme
                let own = if tema == "escuro" {
                    "plumagem-escura"
                } else {
                    "plumagem-clara"
                };
                if !accessibility.is_empty() && background != own {
                    continue;
                }
                choose_scheme(&config, scheme);
                std::fs::write(
                    config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n{}",
                        wallpapers.join(image).display(),
                        if accessibility.is_empty() {
                            String::new()
                        } else {
                            format!("\n[accessibility]\n{accessibility}")
                        }
                    ),
                )
                .unwrap();
                koema_comp.state.load_config(&config);
                koema_comp.state.quality = *level;
                koema_comp.idle(&mut shell);
                let name = format!("volume-{tema}-{background}-{}{variant}", scene.name);
                // the programs start for each picture, and end with it: the players of this server
                // end half a minute after they start
                let players: Vec<usize> = (scene.apps.iter())
                    .map(|(app, icon)| sound.play(app, &[&format!("application.icon_name={icon}")]))
                    .collect();
                // each at its own volume: a new stream of this server starts at 0
                for ((app, _), percent) in scene.apps.iter().zip(volumes) {
                    let (index, ..) = koema_comp.run_until(&mut shell, app, |_, _| sink_input(&sound, app));
                    sound.pactl(&["set-sink-input-volume", &index, &format!("{percent}%")]);
                }
                if scene.opens == Opens::Muted {
                    sound.pactl(&["set-sink-mute", sink.unwrap(), "1"]);
                    let (index, ..) = sink_input(&sound, scene.apps[0].0).unwrap();
                    sound.pactl(&["set-sink-input-mute", &index, "1"]);
                }
                // the pointer's own click, so that the Widget is under the pointer, open
                let button = koema_comp.run_until(&mut shell, "the Widget", |_, _| widget());
                let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
                let bar = bars[0][0].geometry;
                let (x, y, width, height) = seen.extents(&button);
                let on_widget = (
                    f64::from(bar.loc.x + x + width / 2),
                    f64::from(bar.loc.y + y + height / 2),
                );
                koema_comp.press_and_release(on_widget);
                koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
                koema_comp.run_until(&mut shell, "its content", ready);
                let mut held = false;
                let mut taken = false;
                match scene.opens {
                    Opens::Plain | Opens::Muted => {}
                    Opens::TheList => {
                        let open = koema_comp.run_until(&mut shell, "the button of the list", |_, _| {
                            painel()
                                .all("button")
                                .into_iter()
                                .find(|button| button.name.starts_with("Trocar a saída de som"))
                                .cloned()
                        });
                        seen.click(&open);
                        let others = scene.sinks.last().unwrap().split('|').nth(1).unwrap();
                        koema_comp.run_until(&mut shell, "the list", |_, _| {
                            painel().find("toggle button", others).map(|_| ())
                        });
                    }
                    Opens::TheSlider => {
                        let deadline = Instant::now() + TIMEOUT;
                        while !painel()
                            .all("slider")
                            .first()
                            .is_some_and(|slider| slider.focused)
                        {
                            assert!(Instant::now() < deadline, "Tab reaches the slider");
                            koema_comp.type_key(KEY_TAB);
                            // a short wait for the focus to move: the programs the scene has playing
                            // do not last the minute a long one would take
                            run_for(&mut koema_comp, &mut shell, Duration::from_millis(300));
                        }
                    }
                    Opens::TheKnob => {
                        // 65% along the output's slider, inside the Painel's padding of 16
                        let panel = koema_comp.panel_with_the_keyboard(&shell).unwrap().geometry;
                        let slider = painel()
                            .all("slider")
                            .first()
                            .map(|slider| (*slider).clone())
                            .unwrap();
                        let (x, y, width, height) = seen.extents(&slider);
                        let on_knob = (
                            f64::from(panel.loc.x + 16 + x) + f64::from(width) * 0.65,
                            f64::from(panel.loc.y + 16 + y + height / 2),
                        );
                        let time = koema_comp.time();
                        koema_comp.state.pointer_motion(on_knob.into(), time);
                    }
                    Opens::Scrolled(_) | Opens::Scrolling => {
                        let notches = match scene.opens {
                            Opens::Scrolled(notches) => notches,
                            _ => 2,
                        };
                        let panel = koema_comp.panel_with_the_keyboard(&shell).unwrap().geometry;
                        // the list's own room, from under its title to over the line above the footer
                        let top = {
                            let (_, y, _, height) =
                                seen.extents(painel().find("label", "Aplicativos").unwrap());
                            panel.loc.y + 16 + y + height
                        };
                        let bottom = {
                            let footer = painel().find("button", "Configurações de som").cloned().unwrap();
                            panel.loc.y + 16 + seen.extents(&footer).1
                        };
                        // the pointer in the middle of the list, where it stays: the wheel there scrolls the
                        // list, whether it is over a slider (which gives it 48 px a notch) or not
                        let middle = (
                            f64::from(panel.loc.x) + f64::from(panel.size.w) / 2.0,
                            f64::from(top + bottom) / 2.0,
                        );
                        let time = koema_comp.time();
                        koema_comp.state.pointer_motion(middle.into(), time);
                        run_for(&mut koema_comp, &mut shell, Duration::from_millis(100));
                        for _ in 0..notches {
                            notch(&mut koema_comp);
                            run_for(&mut koema_comp, &mut shell, Duration::from_millis(250));
                        }
                        if scene.opens == Opens::Scrolling {
                            // the picture while the bar of the list is still there
                            let output = koema_comp.outputs[0].clone();
                            camera.take(&mut koema_comp.state, &output, &name);
                            taken = true;
                        } else {
                            // away from the list, so that no knob grows under the pointer
                            let time = koema_comp.time();
                            koema_comp.state.pointer_motion((60.0, 420.0).into(), time);
                        }
                    }
                    Opens::Dragging => {
                        let panel = koema_comp.panel_with_the_keyboard(&shell).unwrap().geometry;
                        let slider = painel()
                            .all("slider")
                            .first()
                            .map(|slider| (*slider).clone())
                            .unwrap();
                        let (x, y, width, height) = seen.extents(&slider);
                        let at = |part: f64| {
                            (
                                f64::from(panel.loc.x + 16 + x) + f64::from(width) * part,
                                f64::from(panel.loc.y + 16 + y + height / 2),
                            )
                        };
                        let time = koema_comp.time();
                        koema_comp.state.pointer_motion(at(0.65).into(), time);
                        run_for(&mut koema_comp, &mut shell, Duration::from_millis(100));
                        let time = koema_comp.time();
                        koema_comp
                            .state
                            .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
                        run_for(&mut koema_comp, &mut shell, Duration::from_millis(150));
                        for part in [0.7, 0.75] {
                            let time = koema_comp.time();
                            koema_comp.state.pointer_motion(at(part).into(), time);
                            run_for(&mut koema_comp, &mut shell, Duration::from_millis(150));
                        }
                        held = true;
                    }
                }
                if !taken {
                    koema_comp.idle(&mut shell);
                    // still what the scene plays when the picture is taken, not what was left of it
                    koema_comp.run_until(&mut shell, "its content still", ready);
                    koema_comp.picture(&mut shell, &mut camera, &name, |k, s| {
                        k.panel_with_the_keyboard(s).is_some()
                    });
                }
                // where each title and its first line are, to measure the room between them
                write_places(&folder, &name, &seen, &koema_comp, &shell, scene);
                if held {
                    let time = koema_comp.time();
                    koema_comp
                        .state
                        .pointer_button(BTN_LEFT, ButtonState::Released, time);
                    run_for(&mut koema_comp, &mut shell, Duration::from_millis(100));
                }
                koema_comp.type_key(KEY_ESC);
                koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
                for player in players {
                    sound.stop_player(player);
                }
                koema_comp.state.quality = Level::High;
            }
        }
        drop(shell);
        drop(sound);
    }
}

/// Saves, beside the picture `name`, where on the screen each title of the Painel and the first
/// line under it are, px as `title<TAB>x y width height` a line: what the room between them is
/// measured from.
fn write_places(
    folder: &std::path::Path,
    name: &str,
    seen: &Seen,
    koema_comp: &KoemaComp,
    shell: &ShellSupervisor,
    scene: &Scene,
) {
    let Some(panel) = koema_comp.panel_with_the_keyboard(shell) else {
        return;
    };
    let screen = seen.screen().window("Volume do monitor headless-1");
    let description =
        |entry: Option<&&str>| entry.and_then(|entry| entry.split('|').nth(1)).map(str::to_owned);
    let wanted = [
        ("Saída", description(scene.sinks.first())),
        ("Entrada", description(scene.sources.first())),
        (
            "Aplicativos",
            scene.apps.first().map(|(app, _)| (*app).to_owned()),
        ),
    ];
    let geometry = panel.geometry;
    let mut lines = format!(
        "painel\t{} {} {} {}\n",
        geometry.loc.x, geometry.loc.y, geometry.size.w, geometry.size.h
    );
    for (title, first) in wanted {
        for (what, text) in [
            (title.to_owned(), Some(title.to_owned())),
            (format!("{title}/primeira"), first),
        ] {
            let Some(label) = text.and_then(|text| screen.find("label", &text).cloned()) else {
                continue;
            };
            if let Some((x, y, width, height)) = seen.place(&label) {
                lines += &format!(
                    "{what}\t{} {} {width} {height}\n",
                    panel.geometry.loc.x + 16 + x,
                    panel.geometry.loc.y + 16 + y
                );
            }
        }
    }
    std::fs::write(folder.join(format!("{name}.lugares")), lines).unwrap();
}

/// The Painel do volume (the scene "completo": an output, a microphone, three programs playing)
/// opening from the Ilha's volume Widget and closing back into it, as frames
/// (`painel_in_motion`): `volume-abre-<tema>-<ms>.png` and `volume-fecha-<tema>-<ms>.png`, in each
/// Tema over the other one's papel de parede. The part of the monitor is the Ilha and the whole
/// Painel, the same in every frame.
#[test]
#[ignore]
fn pictures_of_the_painel_do_volume_opening_and_closing() {
    const KEY_ESC: u32 = 1;
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let scene = SCENES.iter().find(|scene| scene.name == "completo").unwrap();
    let runtime_dir = runtime_dir("fotos-volume-movimento");
    let Some(mut sound) = private_sound::Sound::start_with_microphones(
        "runtime-fotos-volume-movimento",
        scene.sinks,
        scene.sources,
    ) else {
        return;
    };
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let sink = scene.sinks[0].split('|').next().unwrap();
    sound.pactl(&["set-sink-volume", sink, "65%"]);
    sound.set_default(sink);
    let source = scene.sources[0].split('|').next().unwrap();
    sound.pactl(&["set-source-volume", source, "40%"]);
    sound.set_default_source(source);
    let volumes = [80, 35, 100];
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let seen = Seen::start("fotos-volume-movimento");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let mut screen = camera::Screen::new(&output);
    let painel = || seen.screen().window("Volume do monitor headless-1");
    let widget = || {
        island_window(&seen.screen(), "main", "headless-1")
            .find("button", "Volume")
            .cloned()
    };
    let temas = [
        ("escuro", "dark", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-escuro-3840x2160.png"),
    ];
    for (n, (tema, scheme, image)) in temas.into_iter().enumerate() {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        // a new shell, so the papel de parede of this Tema is the one behind
        drop(shell);
        shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
        koema_comp.idle(&mut shell);
        // the programs start for each Tema, and end with it, each at its own volume
        let players: Vec<usize> = (scene.apps.iter())
            .map(|(app, icon)| sound.play(app, &[&format!("application.icon_name={icon}")]))
            .collect();
        for ((app, _), percent) in scene.apps.iter().zip(volumes) {
            let (index, ..) = koema_comp.run_until(&mut shell, app, |_, _| sink_input(&sound, app));
            sound.pactl(&["set-sink-input-volume", &index, &format!("{percent}%")]);
        }
        let button = koema_comp.run_until(&mut shell, "the Widget", |_, _| widget());
        let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
        let bar = bars[0][0].geometry;
        let (x, y, width, height) = seen.extents(&button);
        let on_widget = (
            f64::from(bar.loc.x + x + width / 2),
            f64::from(bar.loc.y + y + height / 2),
        );
        painel_in_motion(
            &mut koema_comp,
            &mut shell,
            &mut screen,
            SIZE,
            (&folder, "volume", tema),
            Duration::from_secs(1000 + 10 * n as u64),
            (
                &[0, 17, 33, 50, 67, 83, 100, 133, 167, 200, 250, 300, 333],
                &[0, 17, 33, 50, 83, 117, 150, 167],
            ),
            |k, s, panel| {
                // the Ilha and the whole Painel under it, and room for the shadow
                let ilha = k.islands(s, 1).unwrap()[0][0].geometry;
                let around = ilha.merge(panel.geometry);
                let (left, right) = (around.loc.x - 24, around.loc.x + around.size.w + 24);
                let bottom = around.loc.y + around.size.h + 24;
                Rectangle::new((left, 0).into(), (right - left, bottom).into())
            },
            |k, _| k.press_and_release(on_widget),
            |k, _| k.type_key(KEY_ESC),
            |_, _| {
                let painel = painel();
                let apps = (scene.apps.iter())
                    .all(|(name, _)| painel.find("slider", &format!("Volume de {name}")).is_some());
                apps && painel.all("slider").len() >= 2 && painel.says("Aplicativos")
            },
        );
        for player in players {
            sound.stop_player(player);
        }
    }
}

/// The list of outputs half way, unfolding and folding, in both Temas over both Plumagens:
/// `volume-lista-abrindo-<tema>-<plumagem>.png` and `volume-lista-fechando-<tema>-<plumagem>.png`.
/// The shell draws a frame only when Koema Comp sends it a callback, which stops with Koema Comp's
/// turns: each picture is taken the moment the Painel is a third or more of the way, and the
/// shell stays where it was until the test goes on.
#[test]
#[ignore]
fn pictures_of_the_list_of_outputs_half_way() {
    const KEY_ESC: u32 = 1;
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let scene = SCENES.iter().find(|scene| scene.name == "lista-aberta").unwrap();
    let runtime_dir = runtime_dir("fotos-volume-lista-meio");
    let Some(mut sound) = private_sound::Sound::start_with_microphones(
        "runtime-fotos-volume-lista-meio",
        scene.sinks,
        scene.sources,
    ) else {
        return;
    };
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    sound.pactl(&["set-sink-volume", "alto-falantes", "65%"]);
    sound.set_default("alto-falantes");
    sound.pactl(&["set-source-volume", "microfone", "40%"]);
    sound.set_default_source("microfone");
    let seen = Seen::start("fotos-volume-lista-meio");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let painel = || seen.screen().window("Volume do monitor headless-1");
    let list_button = || {
        painel()
            .all("button")
            .into_iter()
            .find(|button| button.name.starts_with("Trocar a saída de som"))
            .cloned()
    };
    let height = |koema_comp: &KoemaComp, shell: &ShellSupervisor| {
        koema_comp
            .panel_with_the_keyboard(shell)
            .map(|panel| panel.geometry.size.h)
    };
    for (tema, scheme, background, image) in COMBINATIONS {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let players: Vec<usize> = (scene.apps.iter())
            .map(|(app, icon)| sound.play(app, &[&format!("application.icon_name={icon}")]))
            .collect();
        for ((app, _), percent) in scene.apps.iter().zip([80, 35]) {
            let (index, ..) = koema_comp.run_until(&mut shell, app, |_, _| sink_input(&sound, app));
            sound.pactl(&["set-sink-input-volume", &index, &format!("{percent}%")]);
        }
        let button = koema_comp.run_until(&mut shell, "the Widget", |_, _| {
            island_window(&seen.screen(), "main", "headless-1")
                .find("button", "Volume")
                .cloned()
        });
        let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
        let bar = bars[0][0].geometry;
        let (x, y, width, high) = seen.extents(&button);
        koema_comp.press_and_release((
            f64::from(bar.loc.x + x + width / 2),
            f64::from(bar.loc.y + y + high / 2),
        ));
        koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        koema_comp.run_until(&mut shell, "its content", |_, _| {
            let painel = painel();
            (scene.apps.iter())
                .all(|(name, _)| painel.find("slider", &format!("Volume de {name}")).is_some())
                .then_some(())
        });
        koema_comp.idle(&mut shell);
        let closed = height(&koema_comp, &shell).unwrap();
        let output = koema_comp.outputs[0].clone();
        // unfolding: the first frame a third of the list in
        let open = koema_comp.run_until(&mut shell, "the button of the list", |_, _| list_button());
        seen.click(&open);
        koema_comp.run_until(&mut shell, "a third of the list", |k, s| {
            height(k, s).filter(|height| *height >= closed + 36)
        });
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("volume-lista-abrindo-{tema}-{background}"),
        );
        koema_comp.idle(&mut shell);
        let opened = height(&koema_comp, &shell).unwrap();
        // folding: the first frame the Painel has lost a third of the list
        let fold = koema_comp.run_until(&mut shell, "the button of the list", |_, _| list_button());
        seen.click(&fold);
        koema_comp.run_until(&mut shell, "a third of the list gone", |k, s| {
            height(k, s).filter(|height| *height <= opened - 36)
        });
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("volume-lista-fechando-{tema}-{background}"),
        );
        koema_comp.idle(&mut shell);
        assert_eq!(
            height(&koema_comp, &shell),
            Some(closed),
            "folded back to where it began"
        );
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        for player in players {
            sound.stop_player(player);
        }
    }
}
