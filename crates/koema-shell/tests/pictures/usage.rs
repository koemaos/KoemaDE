//! The Ilha's Widgets of the processor and memory and of the network speed, and their Painéis, in
//! both built-in Temas over the light and the dark Plumagem: the Widgets with a light load, a
//! heavy one (the warning colour) and no network; the Painéis with a full graph, a graph that is
//! just starting, with and without swap, with a cable and with a radio, with no network, with the
//! keyboard on the button, with the text at 1,5 times and in alto contraste. The machine is a
//! folder of numbered frames the shell replays (`usage_widgets`), the same in every run.
//!
//! `KOEMA_SCENE` names one scene to draw; the pictures are `usage-<scene>-<tema>-<plumagem>.png`.

use super::*;
use crate::usage_widgets::{Machine, Moment, usual};

/// What a person does before the picture.
#[derive(Clone, Copy, PartialEq)]
enum Opens {
    /// Nothing: the Ilha as it is.
    Nothing,
    /// The Painel of the processor and memory.
    Cpu,
    /// The Painel of the network speed.
    Network,
    /// The same, with the keyboard moved to the button at its foot.
    NetworkWithTheKeyboard,
}

struct Scene {
    name: &'static str,
    machine: fn() -> Machine,
    moments: fn() -> Vec<Moment>,
    opens: Opens,
    /// What `appearance.toml` adds.
    accessibility: &'static str,
}

/// A number from 0 to 1 that always comes out the same for `n`: the machines of the pictures are
/// not random.
fn noise(n: usize) -> f64 {
    let mut x = (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x % 10_000) as f64 / 10_000.0
}

/// An hour of a person at a computer, sixty samples of it: the processor in waves with spikes,
/// the memory creeping up, the network in bursts.
fn busy_day() -> Vec<Moment> {
    (0..60)
        .map(|n| {
            let t = n as f64;
            let cpu = 28.0 + 22.0 * (t / 6.0).sin() + 25.0 * noise(n) * if n % 9 == 4 { 1.8 } else { 0.6 };
            let burst = if (20..34).contains(&n) { 1.0 } else { 0.08 };
            Moment {
                cpu: cpu.clamp(3.0, 100.0),
                memory: 52.0 + t * 0.12,
                swap: 12.0,
                down: (60_000.0 + 3_800_000.0 * noise(n + 100) * burst).round(),
                up: (9_000.0 + 380_000.0 * noise(n + 200) * if (36..44).contains(&n) { 1.0 } else { 0.1 })
                    .round(),
            }
        })
        .collect()
}

fn few() -> Vec<Moment> {
    busy_day().into_iter().skip(24).take(4).collect()
}

fn with_swap() -> Machine {
    Machine {
        swap_kib: 8_000_000,
        ..Machine::new()
    }
}

/// A name that does not fit a line of the Painel, to see where it breaks.
fn long_name() -> Machine {
    Machine {
        cpu_model: Some("Koema Testchip Ultra Plus 16-Core Processor with a Very Long Marketing Name"),
        ..with_swap()
    }
}

/// 8,2 GB of memory, the amount in which "8,2 GB de 8,2 GB" used to say nothing.
fn small_memory() -> Machine {
    Machine {
        memory_kib: 8_007_813,
        ..with_swap()
    }
}

fn eight_cores() -> Machine {
    Machine {
        cores: 8,
        ..Machine::new()
    }
}

fn wifi() -> Machine {
    Machine {
        card: Some(("wlan0", true)),
        ..eight_cores()
    }
}

fn no_card() -> Machine {
    Machine {
        card: None,
        ..eight_cores()
    }
}

fn light() -> Vec<Moment> {
    (0..8)
        .map(|n| {
            Moment::new(
                8.0 + noise(n) * 5.0,
                31.0,
                12_000.0 + noise(n + 5) * 3000.0,
                3_000.0,
            )
        })
        .collect()
}

fn heavy() -> Vec<Moment> {
    (0..8)
        .map(|n| {
            Moment::new(
                95.0 + noise(n) * 4.0,
                95.0,
                88_000_000.0 + noise(n + 5) * 3_000_000.0,
                4_500_000.0,
            )
        })
        .collect()
}

fn full_memory() -> Vec<Moment> {
    busy_day()
        .into_iter()
        .enumerate()
        .map(|(n, moment)| Moment {
            memory: 80.0 + (n as f64 * 0.27).min(16.0),
            swap: 70.0,
            ..moment
        })
        .collect()
}

/// All but a sliver of the memory in use, and a busy network: 138 kB/s down and 35 kB/s up at the end.
fn nearly_full() -> Vec<Moment> {
    busy_day()
        .into_iter()
        .map(|moment| Moment {
            memory: 99.8,
            swap: 70.0,
            ..moment
        })
        .collect()
}

const SCENES: [Scene; 21] = [
    Scene {
        name: "ilha-uso-baixo",
        machine: eight_cores,
        moments: light,
        opens: Opens::Nothing,
        accessibility: "",
    },
    Scene {
        name: "ilha-uso-medio",
        machine: eight_cores,
        moments: usual,
        opens: Opens::Nothing,
        accessibility: "",
    },
    Scene {
        name: "ilha-uso-alto",
        machine: eight_cores,
        moments: heavy,
        opens: Opens::Nothing,
        accessibility: "",
    },
    Scene {
        name: "ilha-sem-rede",
        machine: no_card,
        moments: light,
        opens: Opens::Nothing,
        accessibility: "",
    },
    Scene {
        name: "ilha-texto-grande",
        machine: eight_cores,
        moments: usual,
        opens: Opens::Nothing,
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
    },
    Scene {
        name: "ilha-texto-grande-taxas",
        machine: eight_cores,
        moments: busy_day,
        opens: Opens::Nothing,
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
    },
    Scene {
        name: "ilha-alto-contraste",
        machine: eight_cores,
        moments: heavy,
        opens: Opens::Nothing,
        accessibility: "\n[accessibility]\nhigh_contrast = true\n",
    },
    Scene {
        name: "cpu-cheio",
        machine: eight_cores,
        moments: busy_day,
        opens: Opens::Cpu,
        accessibility: "",
    },
    Scene {
        name: "cpu-poucas-amostras",
        machine: eight_cores,
        moments: few,
        opens: Opens::Cpu,
        accessibility: "",
    },
    Scene {
        name: "cpu-com-troca",
        machine: with_swap,
        moments: busy_day,
        opens: Opens::Cpu,
        accessibility: "",
    },
    Scene {
        name: "cpu-memoria-cheia",
        machine: with_swap,
        moments: full_memory,
        opens: Opens::Cpu,
        accessibility: "",
    },
    Scene {
        name: "cpu-memoria-pequena-quase-cheia",
        machine: small_memory,
        moments: nearly_full,
        opens: Opens::Cpu,
        accessibility: "",
    },
    Scene {
        name: "cpu-texto-grande",
        machine: long_name,
        moments: busy_day,
        opens: Opens::Cpu,
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
    },
    Scene {
        name: "cpu-alto-contraste",
        machine: with_swap,
        moments: busy_day,
        opens: Opens::Cpu,
        accessibility: "\n[accessibility]\nhigh_contrast = true\n",
    },
    Scene {
        name: "rede-cabo",
        machine: eight_cores,
        moments: busy_day,
        opens: Opens::Network,
        accessibility: "",
    },
    Scene {
        name: "rede-wifi",
        machine: wifi,
        moments: busy_day,
        opens: Opens::Network,
        accessibility: "",
    },
    Scene {
        name: "rede-poucas-amostras",
        machine: eight_cores,
        moments: few,
        opens: Opens::Network,
        accessibility: "",
    },
    Scene {
        name: "rede-sem-rede",
        machine: no_card,
        moments: few,
        opens: Opens::Network,
        accessibility: "",
    },
    Scene {
        name: "rede-teclado-no-botao",
        machine: eight_cores,
        moments: busy_day,
        opens: Opens::NetworkWithTheKeyboard,
        accessibility: "",
    },
    Scene {
        name: "rede-alto-contraste",
        machine: wifi,
        moments: busy_day,
        opens: Opens::Network,
        accessibility: "\n[accessibility]\nhigh_contrast = true\n",
    },
    Scene {
        name: "rede-texto-grande",
        machine: eight_cores,
        moments: busy_day,
        opens: Opens::Network,
        accessibility: "\n[accessibility]\ntext_scale = 1.5\n",
    },
];

#[test]
#[ignore]
fn pictures_of_the_usage_widgets_and_their_paineis_in_both_temas() {
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    // the scenes named in KOEMA_SCENE (a comma between them), to look at some while they are drawn
    let only = std::env::var("KOEMA_SCENE").ok();
    let wanted = |scene: &Scene| {
        only.as_deref()
            .is_none_or(|only| only.split(',').any(|name| name == scene.name))
    };
    for scene in SCENES.iter().filter(|scene| wanted(scene)) {
        let runtime_dir = runtime_dir(&format!("fotos-usage-{}", scene.name));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"cpu_memory\", \"network_speed\", \"clock\", \"quick_settings\"]\n",
        );
        (scene.machine)().write(&runtime_dir, &(scene.moments)());
        let config = runtime_dir.join("config/koema");
        let seen = Seen::start(&format!("fotos-usage-{}", scene.name));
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
            let name = format!("usage-{}-{tema}-{background}", scene.name);
            let cpu = koema_comp.run_until(&mut shell, "the processor Widget", |_, _| {
                widget("Processador e memória", "Processador ")
            });
            let network = koema_comp.run_until(&mut shell, "the network Widget", |_, _| {
                widget("Velocidade da rede", "")
            });
            koema_comp.idle(&mut shell);
            if scene.opens == Opens::Nothing {
                koema_comp.picture(&mut shell, &mut camera, &name, |_, _| true);
                continue;
            }
            let (button, title, ready) = match scene.opens {
                Opens::Cpu => (cpu, "Processador e memória do monitor headless-1", "Memória"),
                _ => (network, "Velocidade da rede do monitor headless-1", "Descida"),
            };
            let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
            let bar = bars[0][0].geometry;
            let (x, y, width, height) = seen.extents(&button);
            koema_comp.press_and_release((
                f64::from(bar.loc.x + x + width / 2),
                f64::from(bar.loc.y + y + height / 2),
            ));
            koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
            koema_comp.run_until(&mut shell, "its content", |_, _| {
                let painel = seen.screen().window(title);
                (painel.says(ready) && painel.says("agora")).then_some(())
            });
            if scene.opens == Opens::NetworkWithTheKeyboard {
                // a key at least once: a window that opens may give its only button the focus
                // without the ring, which a key brings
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
                    let focused = seen
                        .screen()
                        .window(title)
                        .find("button", "Configurações de rede")
                        .is_some_and(|button| button.focused);
                    // the window may give its only button the focus by itself when it is made
                    // active, with no ring: a key that comes after that is the one that shows it
                    if focused && keys >= 2 {
                        break;
                    }
                    assert!(Instant::now() < deadline, "Tab reaches the button");
                }
                // longer than the 3 s after which GTK takes the ring off by itself
                let waited = Instant::now() + Duration::from_millis(3500);
                while Instant::now() < waited {
                    koema_comp.turn(&mut shell);
                    thread::sleep(Duration::from_millis(5));
                }
            }
            koema_comp.idle(&mut shell);
            koema_comp.picture(&mut shell, &mut camera, &name, |k, s| {
                k.panel_with_the_keyboard(s).is_some()
            });
            koema_comp.type_key(KEY_ESC);
            koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        }
        drop(shell);
    }
}
