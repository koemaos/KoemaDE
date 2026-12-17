//! The Ilha's battery and brightness Widgets and their Painéis, in both built-in Temas over the
//! light and the dark Plumagem: the Ilha with the battery charging, normal, full, low and
//! critical, with no battery (this machine's case), with the brightness at the least, in the
//! middle and at the most and with no screen; the Painéis in those states, with the daemon of the
//! power plans and without it, with a plan the system refuses, with the keyboard on a plan and on
//! the slider, with the text at 1,5 times and in alto contraste. The machine is a fake UPower, a
//! fake power-profiles daemon and a fake logind on a private bus, and a folder of backlights: never
//! this computer's battery, plans or screen.
//!
//! `KOEMA_SCENE` names some scenes to draw, with a comma between; the pictures are
//! `bateria-brilho-<scene>-<tema>-<plumagem>.png`.

use super::*;
use crate::{
    private_logind::Logind,
    private_power::{Battery, Daemon, Ppd, Upower},
};

/// What a person does before the picture.
#[derive(Clone, Copy, PartialEq)]
enum Opens {
    /// Nothing: the Ilha as it is.
    Nothing,
    /// The Painel of the battery.
    Battery,
    /// The Painel of the brightness.
    Brightness,
}

/// What is done once the Painel is open.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    /// A click on a plan the system refuses.
    RefusedPlan,
    /// The keyboard on the second plan, long enough for the ring to be the one that stays.
    KeyboardOnAPlan,
    /// The keyboard on the slider.
    KeyboardOnTheSlider,
    /// A click on a mode of the luz noturna when `koema-comp.toml` cannot be written.
    BrokenNightLight,
}

struct Scene {
    name: &'static str,
    /// UPower: `None` is no UPower at all, `Some(None)` a machine of mesa.
    battery: Option<Option<Battery>>,
    /// The daemon's plans and the one in force; `None` is no daemon.
    plans: Option<(&'static [&'static str], &'static str)>,
    degraded: &'static str,
    /// The backlight: its step and its most; `None` is no screen the system dims.
    backlight: Option<(u32, u32)>,
    /// logind refuses the first change of the brightness.
    refused_brightness: bool,
    /// The whole `koema-comp.toml`.
    koema_comp: &'static str,
    opens: Opens,
    then: Then,
    /// What `appearance.toml` adds.
    accessibility: &'static str,
}

const ALL_PLANS: &[&str] = &["power-saver", "balanced", "performance"];

const fn battery(
    percentage: f64,
    state: u32,
    time_to_empty: i64,
    time_to_full: i64,
) -> Option<Option<Battery>> {
    Some(Some(Battery {
        kind: 2,
        state,
        percentage,
        time_to_empty,
        time_to_full,
    }))
}

const BASE: Scene = Scene {
    name: "",
    battery: battery(73.0, 1, 0, 4800),
    plans: Some((ALL_PLANS, "balanced")),
    degraded: "",
    backlight: Some((120, 400)),
    refused_brightness: false,
    koema_comp: "",
    opens: Opens::Nothing,
    then: Then::Nothing,
    accessibility: "",
};

const SCHEDULED: &str = "[night_light]\nmode = \"schedule\"\nfrom = \"21:30\"\nto = \"23:45\"\n";

const SCENES: &[Scene] = &[
    // the Ilha alone
    Scene {
        name: "ilha-carregando",
        ..BASE
    },
    Scene {
        name: "ilha-normal",
        battery: battery(60.0, 2, 9000, 0),
        backlight: Some((240, 400)),
        ..BASE
    },
    Scene {
        name: "ilha-cheia",
        battery: battery(100.0, 4, 0, 0),
        backlight: Some((400, 400)),
        ..BASE
    },
    Scene {
        name: "ilha-baixa",
        battery: battery(18.0, 2, 2700, 0),
        backlight: Some((20, 400)),
        ..BASE
    },
    Scene {
        name: "ilha-critica",
        battery: battery(6.0, 2, 600, 0),
        backlight: None,
        ..BASE
    },
    Scene {
        name: "ilha-sem-bateria",
        battery: Some(None),
        ..BASE
    },
    Scene {
        name: "ilha-texto-grande",
        battery: battery(6.0, 2, 600, 0),
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
        ..BASE
    },
    Scene {
        name: "ilha-alto-contraste",
        battery: battery(18.0, 2, 2700, 0),
        accessibility: "\n[accessibility]\nhigh_contrast = true\n",
        ..BASE
    },
    // the Painel of the battery
    Scene {
        name: "bateria-carregando",
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-reduzido",
        battery: battery(60.0, 2, 9000, 0),
        degraded: "high-operating-temperature",
        plans: Some((ALL_PLANS, "performance")),
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-baixa",
        battery: battery(18.0, 2, 2700, 0),
        plans: Some((ALL_PLANS, "power-saver")),
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-critica",
        battery: battery(6.0, 2, 600, 0),
        plans: Some((ALL_PLANS, "power-saver")),
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-cheia",
        battery: battery(100.0, 4, 0, 0),
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-sem-estimativa",
        battery: battery(41.0, 2, 0, 0),
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-sem-servico",
        plans: None,
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-so-dois-planos",
        plans: Some((&["power-saver", "balanced"], "balanced")),
        opens: Opens::Battery,
        ..BASE
    },
    Scene {
        name: "bateria-recusa",
        opens: Opens::Battery,
        then: Then::RefusedPlan,
        ..BASE
    },
    Scene {
        name: "bateria-teclado",
        opens: Opens::Battery,
        then: Then::KeyboardOnAPlan,
        ..BASE
    },
    Scene {
        name: "bateria-texto-grande",
        battery: battery(18.0, 2, 2700, 0),
        degraded: "lap-detected",
        opens: Opens::Battery,
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
        ..BASE
    },
    Scene {
        name: "bateria-alto-contraste",
        battery: battery(6.0, 2, 600, 0),
        opens: Opens::Battery,
        accessibility: "\n[accessibility]\nhigh_contrast = true\n",
        ..BASE
    },
    // the Painel of the brightness
    Scene {
        name: "brilho-meio",
        opens: Opens::Brightness,
        ..BASE
    },
    Scene {
        name: "brilho-minimo",
        backlight: Some((20, 400)),
        koema_comp: "[night_light]\nmode = \"on\"\n",
        opens: Opens::Brightness,
        ..BASE
    },
    Scene {
        name: "brilho-maximo",
        backlight: Some((400, 400)),
        koema_comp: SCHEDULED,
        opens: Opens::Brightness,
        ..BASE
    },
    Scene {
        name: "brilho-sem-tela",
        backlight: None,
        koema_comp: SCHEDULED,
        opens: Opens::Brightness,
        ..BASE
    },
    Scene {
        name: "brilho-recusado",
        refused_brightness: true,
        opens: Opens::Brightness,
        ..BASE
    },
    Scene {
        name: "brilho-teclado-no-controle",
        opens: Opens::Brightness,
        then: Then::KeyboardOnTheSlider,
        ..BASE
    },
    Scene {
        name: "brilho-erro-no-arquivo",
        koema_comp: "[night_light\nmode =",
        opens: Opens::Brightness,
        then: Then::BrokenNightLight,
        ..BASE
    },
    Scene {
        name: "brilho-texto-grande",
        koema_comp: SCHEDULED,
        opens: Opens::Brightness,
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
        ..BASE
    },
    Scene {
        name: "brilho-alto-contraste",
        koema_comp: SCHEDULED,
        opens: Opens::Brightness,
        accessibility: "\n[accessibility]\nhigh_contrast = true\n",
        ..BASE
    },
];

#[test]
#[ignore]
fn pictures_of_the_battery_and_brightness_widgets_and_their_paineis_in_both_temas() {
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let only = std::env::var("KOEMA_SCENE").ok();
    let wanted = |scene: &Scene| {
        only.as_deref()
            .is_none_or(|only| only.split(',').any(|name| name == scene.name))
    };
    for scene in SCENES.iter().filter(|scene| wanted(scene)) {
        let name = format!("fb-{}", scene.name);
        let runtime_dir = runtime_dir(&name);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"battery\", \"brightness\", \"clock\", \"quick_settings\"]\n",
        );
        let config = runtime_dir.join("config/koema");
        std::fs::write(config.join("koema-comp.toml"), scene.koema_comp).unwrap();
        // the screen the system dims, and the program the foot of a Painel would start
        let device = runtime_dir.join("backlight/intel_backlight");
        if let Some((value, max)) = scene.backlight {
            std::fs::create_dir_all(&device).unwrap();
            std::fs::write(device.join("type"), "raw\n").unwrap();
            std::fs::write(device.join("max_brightness"), format!("{max}\n")).unwrap();
            std::fs::write(device.join("brightness"), format!("{value}\n")).unwrap();
        }
        let system = Bus::system(&runtime_dir);
        let logind = Logind::start(&system.address);
        logind.script.lock().unwrap().backlights = Some(runtime_dir.join("backlight"));
        let upower = scene
            .battery
            .map(|battery| Upower::start(&system.address, battery));
        let ppd = scene
            .plans
            .map(|(plans, active)| Ppd::start(&system.address, Daemon::Upower, plans, active));
        if let Some(ppd) = &ppd {
            ppd.script.lock().unwrap().refused = scene.then == Then::RefusedPlan;
            if !scene.degraded.is_empty() {
                ppd.set_degraded(scene.degraded);
            }
        }
        let _keep = (&upower, &ppd);
        let seen = Seen::start(&name);
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        let ilha = || island_window(&seen.screen(), "main", "headless-1");
        let widget = |name: &str, says: &str| {
            let ilha = ilha();
            let node = ilha.find("button", name)?;
            seen.description(node).starts_with(says).then(|| node.clone())
        };
        let temas = [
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
        for (tema, scheme, background, image) in temas {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!(
                    "[wallpaper]\nimage = \"{}\"\n{}",
                    wallpapers.join(image).display(),
                    scene.accessibility
                ),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            koema_comp.idle(&mut shell);
            let picture = format!("bateria-brilho-{}-{tema}-{background}", scene.name);
            // the Widgets, once the machine has told them what it is
            let battery = matches!(scene.battery, Some(Some(_))).then(|| {
                koema_comp.run_until(&mut shell, "the battery Widget", |_, _| widget("Bateria", ""))
            });
            let brightness = koema_comp.run_until(&mut shell, "the brightness Widget", |_, _| {
                widget(
                    "Brilho",
                    if scene.backlight.is_some() {
                        "Brilho: "
                    } else {
                        "Nenhuma tela"
                    },
                )
            });
            koema_comp.idle(&mut shell);
            if scene.refused_brightness && scene.opens == Opens::Nothing {
                unreachable!("a refused brightness is shown by its Painel");
            }
            if scene.opens == Opens::Nothing {
                koema_comp.picture(&mut shell, &mut camera, &picture, |_, _| true);
                continue;
            }
            let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
            let bar = bars[0][0].geometry;
            let place = |node: &crate::seen::Node| {
                let (x, y, width, height) = seen.extents(node);
                (
                    f64::from(bar.loc.x + x + width / 2),
                    f64::from(bar.loc.y + y + height / 2),
                )
            };
            let (button, title, ready) = match scene.opens {
                Opens::Battery => (
                    battery.expect("a battery to open"),
                    "Bateria do monitor headless-1",
                    "Configurações de energia",
                ),
                _ => (
                    brightness,
                    "Brilho do monitor headless-1",
                    "Configurações da luz noturna",
                ),
            };
            if scene.refused_brightness {
                // another session in front: logind refuses the first change
                logind.script.lock().unwrap().in_foreground = false;
                let at = place(&button);
                let time = koema_comp.time();
                koema_comp.state.pointer_motion(at.into(), time);
                let frame = smithay::input::pointer::AxisFrame::new(time)
                    .source(smithay::backend::input::AxisSource::Wheel)
                    .value(smithay::backend::input::Axis::Vertical, -15.0)
                    .v120(smithay::backend::input::Axis::Vertical, -120);
                koema_comp.state.pointer_axis(frame);
                koema_comp.run_until(&mut shell, "the refusal", |_, _| {
                    widget("Brilho", "Brilho: 30%. O sistema não deixou")
                });
            }
            let at = place(&button);
            koema_comp.press_and_release(at);
            koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
            koema_comp.run_until(&mut shell, "its content", |_, _| {
                seen.screen().window(title).says(ready).then_some(())
            });
            let painel = || seen.screen().window(title);
            match scene.then {
                Then::Nothing => {}
                Then::RefusedPlan => {
                    let plan = painel().find("toggle button", "Desempenho").cloned().unwrap();
                    seen.click(&plan);
                    koema_comp.run_until(&mut shell, "the refusal said", |_, _| {
                        (painel().nodes().iter())
                            .any(|node| node.name.starts_with("Não foi possível mudar o plano"))
                            .then_some(())
                    });
                }
                Then::BrokenNightLight => {
                    let mode = painel().find("toggle button", "Ligada").cloned().unwrap();
                    seen.click(&mode);
                    koema_comp.run_until(&mut shell, "the reason said", |_, _| {
                        (painel().nodes().iter())
                            .any(|node| node.name.starts_with("Não foi possível mudar a luz noturna"))
                            .then_some(())
                    });
                }
                Then::KeyboardOnAPlan | Then::KeyboardOnTheSlider => {
                    // Tab to what was asked for: a key at least, which is what shows the ring
                    let wants = |scene: &Scene| match scene.then {
                        Then::KeyboardOnTheSlider => ("slider", "Brilho"),
                        _ => ("toggle button", "Equilibrado"),
                    };
                    let (role, called) = wants(scene);
                    let deadline = Instant::now() + TIMEOUT;
                    let mut keys = 0;
                    loop {
                        koema_comp.type_key(KEY_TAB);
                        keys += 1;
                        let moved = Instant::now() + Duration::from_millis(300);
                        while Instant::now() < moved {
                            koema_comp.turn(&mut shell);
                            thread::sleep(Duration::from_millis(5));
                        }
                        let on = painel().find(role, called).is_some_and(|node| node.focused);
                        if on && keys >= 1 {
                            break;
                        }
                        assert!(Instant::now() < deadline, "Tab reaches {called}");
                    }
                    // longer than the 3 s after which GTK takes the ring off by itself
                    let waited = Instant::now() + Duration::from_millis(3500);
                    while Instant::now() < waited {
                        koema_comp.turn(&mut shell);
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            koema_comp.idle(&mut shell);
            koema_comp.picture(&mut shell, &mut camera, &picture, |k, s| {
                k.panel_with_the_keyboard(s).is_some()
            });
            koema_comp.type_key(KEY_ESC);
            koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        }
        drop(shell);
    }
}
