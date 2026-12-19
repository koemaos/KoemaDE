//! The Painéis of the Ilha's network, Bluetooth, media and notifications Widgets, in both
//! built-in Temas over the light and the dark Plumagem, against fakes on the test's own buses:
//! with their data full, empty, long, scrolling, with the service gone and with an error. The
//! scenes that matter most are also taken with the text at 1,5 and in alto contraste. Every
//! name, network, device and song is made up for the picture.

use super::*;
use koema_config::koema_comp::Level;

/// Whether a scene holds the pointer's button down: [`Rig::close`] lets it go.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;

/// The Temas over the Plumagens: the name of the Tema, its scheme, the Plumagem's name and its
/// image.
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

/// The ways a picture of a scene with `variants` is taken besides the usual: the text at 1,5 and
/// the alto contraste, only on the Plumagem the Tema is made for.
const VARIANTS: [(&str, &str); 3] = [
    ("", ""),
    ("-texto-grande", "text_scale = 1.5\n"),
    ("-alto-contraste", "high_contrast = true\n"),
];

/// The shell, Koema Comp and a camera, for the scenes of one Painel.
struct Rig {
    // the shell goes before what it talks to
    shell: ShellSupervisor,
    koema_comp: KoemaComp,
    seen: Seen,
    camera: Camera,
    config: std::path::PathBuf,
    folder: std::path::PathBuf,
    wallpapers: std::path::PathBuf,
}

impl Rig {
    /// `None` without a camera. `runtime_dir` has the Ilha and the services' buses made already.
    fn start(runtime_dir: &std::path::Path, name: &str, bus: Option<&Bus>) -> Option<Self> {
        let camera = Camera::new()?;
        let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
        let seen = Seen::start(&format!("fotos-{name}"));
        let mut koema_comp = KoemaComp::new();
        // a narrow monitor for the scene that wants one
        let size = if name.contains("monitor-estreito") { (640, 480) } else { SIZE };
        koema_comp.add_monitor("1", size);
        let mut shell = real_shell(runtime_dir, None, bus, Some(&seen));
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[size]));
        Some(Self {
            shell,
            koema_comp,
            seen,
            camera,
            config: runtime_dir.join("config/koema"),
            folder,
            wallpapers: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers"),
        })
    }

    /// Opens the Painel with the pointer's own click on the Widget, which stays under the pointer.
    fn open(&mut self, widget: &str) {
        let seen = &self.seen;
        let button = self
            .koema_comp
            .run_until(&mut self.shell, "the Widget", |_, _| widget_in(seen, widget));
        let bars = self
            .koema_comp
            .run_until(&mut self.shell, "the bar", |k, s| k.islands(s, 1));
        let bar = bars[0][0].geometry;
        let (x, y, width, height) = self.seen.extents(&button);
        let on_widget = (
            f64::from(bar.loc.x + x + width / 2),
            f64::from(bar.loc.y + y + height / 2),
        );
        self.koema_comp.press_and_release(on_widget);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    }

    /// Esc until the Painel is gone: a field open in it goes first.
    fn close(&mut self) {
        // a button a scene held down is let go first, away from what it was on
        if HELD.swap(false, std::sync::atomic::Ordering::SeqCst) {
            let time = self.koema_comp.time();
            self.koema_comp.state.pointer_motion((2.0, 2.0).into(), time);
            self.koema_comp
                .state
                .pointer_button(BTN_LEFT, ButtonState::Released, time);
            self.koema_comp.idle(&mut self.shell);
        }
        for _ in 0..4 {
            self.koema_comp.type_key(KEY_ESC);
            self.koema_comp.idle(&mut self.shell);
            if self.koema_comp.no_panel(&self.shell, None).is_some() {
                return;
            }
        }
        self.koema_comp
            .run_until(&mut self.shell, "the Painel closed", |k, s| k.no_panel(s, None));
    }

    /// What the picture `name` is of, told beside it: the Painel's place on the screen and where each
    /// text and switch is, px as `text<TAB>x y width height` a line, for the contrast to be measured
    /// on the picture.
    fn write_places(&self, name: &str, window: &str) {
        let Some(panel) = self.koema_comp.panel_with_the_keyboard(&self.shell) else {
            return;
        };
        let g = panel.geometry;
        let mut lines = format!("painel\t{} {} {} {}\n", g.loc.x, g.loc.y, g.size.w, g.size.h);
        let screen = painel_of(&self.seen, window);
        // the Ajustes rápidos keep 12 px round their content, the other Painéis 16
        let pad = if window == "Ajustes rápidos" { 12 } else { 16 };
        for node in screen
            .nodes()
            .iter()
            .filter(|node| node.role == "label" || node.role == "switch")
        {
            // a control is told apart by its role before its name
            let kind = if node.role == "switch" { "@switch " } else { "" };
            if let Some((x, y, width, height)) = self.seen.place(node) {
                lines += &format!(
                    "{kind}{}\t{} {} {width} {height}\n",
                    node.name.replace('\t', " "),
                    g.loc.x + pad + x,
                    g.loc.y + pad + y
                );
            }
        }
        std::fs::write(self.folder.join(format!("{name}.lugares")), lines).unwrap();
    }

    /// The pictures of one scene of the Painel `window`, which `widget` opens, named
    /// `<prefix>-<tema>-<plumagem>-<scene>[<variant>]`, in every Tema over every Plumagem (and the
    /// variants, with `variants`). `ready` says the Painel's content is there; `act` does what a
    /// person does in the Painel before the picture.
    #[allow(clippy::too_many_arguments)]
    fn shoot(
        &mut self,
        prefix: &str,
        scene: &str,
        variants: bool,
        widget: &str,
        window: &str,
        ready: &dyn Fn(&seen::Screen) -> bool,
        before: &mut dyn FnMut(&mut KoemaComp, &mut ShellSupervisor),
        act: &mut dyn FnMut(&mut KoemaComp, &mut ShellSupervisor, &Seen),
    ) {
        let only = std::env::var("KOEMA_SCENE").ok();
        if only.as_deref().is_some_and(|only| only != scene) {
            return;
        }
        let looks: &[(&str, &str)] = if variants { &VARIANTS } else { &VARIANTS[..1] };
        for (tema, scheme, background, image) in COMBINATIONS {
            for (variant, accessibility) in looks {
                // the text at 1,5 and the alto contraste only on the Plumagem of the Tema's own scheme
                let own = if tema == "escuro" {
                    "plumagem-escura"
                } else {
                    "plumagem-clara"
                };
                if !accessibility.is_empty() && background != own {
                    continue;
                }
                choose_scheme(&self.config, scheme);
                std::fs::write(
                    self.config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n{}",
                        self.wallpapers.join(image).display(),
                        if accessibility.is_empty() {
                            String::new()
                        } else {
                            format!("\n[accessibility]\n{accessibility}")
                        }
                    ),
                )
                .unwrap();
                self.koema_comp.state.load_config(&self.config);
                self.koema_comp.state.quality = Level::High;
                self.koema_comp.idle(&mut self.shell);
                let name = format!("{prefix}-{tema}-{background}-{scene}{variant}");
                before(&mut self.koema_comp, &mut self.shell);
                self.open(widget);
                let seen = &self.seen;
                self.koema_comp.run_until(&mut self.shell, "its content", |_, _| {
                    ready(&painel_of(seen, window)).then_some(())
                });
                act(&mut self.koema_comp, &mut self.shell, &self.seen);
                self.koema_comp.idle(&mut self.shell);
                self.koema_comp
                    .picture(&mut self.shell, &mut self.camera, &name, |k, s| {
                        k.panel_with_the_keyboard(s).is_some()
                    });
                self.write_places(&name, window);
                self.close();
            }
        }
    }
}

/// The Painel's window, as the accessibility tree names it.
fn painel_of(seen: &Seen, window: &str) -> seen::Screen {
    // a window named in full is the one of a scene in another language
    let name = if window.ends_with("headless-1") {
        window.to_owned()
    } else {
        format!("{window} do monitor headless-1")
    };
    seen.screen().window(&name)
}

/// The Ilha's button `name`.
fn widget_in(seen: &Seen, name: &str) -> Option<seen::Node> {
    let screen = seen.screen();
    island_window(&screen, "main", "headless-1")
        .find("button", name)
        // the window of a scene in another language is named in it: no Painel is open then
        .or_else(|| screen.find("button", name))
        .cloned()
}

/// Tab until the `role` `name` of the Painel `window` has the keyboard.
fn tab_until(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    window: &str,
    role: &str,
    name: &str,
) {
    for tried in 0..24 {
        // one key at least: the Painel opens with the keyboard on its first control, and the ring
        // shows only once a key was pressed
        if tried > 0
            && painel_of(seen, window)
                .find(role, name)
                .is_some_and(|node| node.focused)
        {
            return;
        }
        koema_comp.type_key(KEY_TAB);
        koema_comp.idle(shell);
    }
    panic!(
        "the keyboard never reached {role} {name}, in\n{}",
        painel_of(seen, window).dump()
    );
}

/// What a person does in the Painel before the picture.
type Act<'a> = Box<dyn FnMut(&mut KoemaComp, &mut ShellSupervisor, &Seen) + 'a>;

/// Does nothing before the picture.
fn plain(_: &mut KoemaComp, _: &mut ShellSupervisor, _: &Seen) {}

/// Does nothing before the Painel opens.
fn nothing(_: &mut KoemaComp, _: &mut ShellSupervisor) {}

/// A cover for the pictures: rings of light on a night blue, `side` px a side.
fn write_cover(path: &std::path::Path, side: u32) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), side, side);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let centre = f64::from(side) / 2.0;
    let pixels: Vec<u8> = (0..side)
        .flat_map(|y| {
            (0..side).flat_map(move |x| {
                let (dx, dy) = (f64::from(x) - centre, f64::from(y) - centre);
                let d = (dx * dx + dy * dy).sqrt() / centre;
                let ring = ((d * 9.0).sin() * 0.5 + 0.5) * (1.0 - d).clamp(0.0, 1.0);
                let warm = (1.0 - d).clamp(0.0, 1.0);
                [
                    (24.0 + 200.0 * ring * warm + 40.0 * warm) as u8,
                    (38.0 + 120.0 * ring) as u8,
                    (86.0 + 120.0 * (1.0 - d).clamp(0.0, 1.0)) as u8,
                ]
            })
        })
        .collect();
    writer.write_image_data(&pixels).unwrap();
}

/// The Painel do Wi-Fi in its states.
#[test]
#[ignore]
fn pictures_of_the_painel_de_rede_in_both_temas() {
    use crate::private_nm::{Connect, Nm, ap};
    const NAME: &str = "Rede";
    for scene in [
        "cheio",
        "senha",
        "lista-longa",
        "nome-comprido",
        "desligado",
        "erro",
        "sem-servico",
        "cabo",
        "foco",
        "foco-no-pe",
        "foco-no-interruptor",
    ] {
        if std::env::var("KOEMA_SCENE").is_ok_and(|only| only != scene) {
            continue;
        }
        let runtime_dir = runtime_dir(&format!("fotos-rede-{scene}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"network\", \"quick_settings\"]\n",
        );
        let system = Bus::system(&runtime_dir);
        let mut aps = vec![
            ap(b"Casa", 88, true),
            ap("Café da esquina".as_bytes(), 62, false),
            ap(b"Vizinho", 45, true),
            ap(b"Longe", 12, true),
        ];
        let mut saved: Vec<(&[u8], bool)> = vec![(b"Casa", true)];
        let (wifi, cable) = match scene {
            "desligado" => (Some(false), false),
            "cabo" => (None, true),
            _ => (Some(true), false),
        };
        if scene == "nome-comprido" {
            aps.push(ap(
                "Rede do escritório do segundo andar do prédio novo".as_bytes(),
                70,
                true,
            ));
        }
        if scene == "lista-longa" {
            aps.extend((0..30).map(|n| {
                ap(
                    format!("Rede {n:02}").as_bytes(),
                    20 + (n % 5) as u8 * 15,
                    n % 3 != 0,
                )
            }));
            saved.push((b"Longe", true));
        }
        // the service itself is gone in "sem-servico": nothing answers on the system bus
        let nm = (scene != "sem-servico").then(|| Nm::start(&system.address, wifi, cable, aps, &saved));
        let Some(mut rig) = Rig::start(&runtime_dir, &format!("rede-{scene}"), None) else {
            return;
        };
        let networks = |painel: &seen::Screen| painel.find("button", "Casa").is_some_and(|b| b.sensitive);
        match scene {
            "cheio"
            | "senha"
            | "lista-longa"
            | "nome-comprido"
            | "erro"
            | "foco"
            | "foco-no-pe"
            | "foco-no-interruptor" => {
                let nm = nm.as_ref().unwrap();
                nm.script.lock().unwrap().connect = Connect::Works;
                // connected to Casa, which the Painel says, once
                rig.open("Rede");
                let casa = rig.koema_comp.run_until(&mut rig.shell, "the networks", |_, _| {
                    painel_of(&rig.seen, NAME)
                        .find("button", "Casa")
                        .filter(|b| b.sensitive)
                        .cloned()
                });
                rig.seen.click(&casa);
                rig.koema_comp.run_until(&mut rig.shell, "connected", |_, _| {
                    painel_of(&rig.seen, NAME).says("Conectado a Casa").then_some(())
                });
                rig.close();
                if scene == "erro" {
                    nm.script.lock().unwrap().connect = Connect::Fails;
                }
            }
            _ => {}
        }
        match scene {
            "senha" => {
                let field = |painel: &seen::Screen| {
                    painel
                        .nodes()
                        .iter()
                        .find(|node| node.name == "Senha de Vizinho" && node.role != "label")
                        .cloned()
                };
                rig.shoot(
                    "rede",
                    scene,
                    true,
                    "Rede",
                    NAME,
                    &|painel| networks(painel),
                    &mut nothing,
                    &mut |koema_comp, shell, seen| {
                        let screen = seen.screen().window("Rede do monitor headless-1");
                        seen.click(screen.find("button", "Vizinho").unwrap());
                        koema_comp.run_until(shell, "the field", |_, _| {
                            field(&seen.screen().window("Rede do monitor headless-1"))
                                .filter(|entry| entry.focused)
                        });
                        koema_comp.type_text("umasenha");
                        koema_comp.run_until(shell, "typed", |_, _| {
                            seen.screen()
                                .window("Rede do monitor headless-1")
                                .find("button", "Conectar")
                                .filter(|b| b.sensitive)
                                .map(|_| ())
                        });
                    },
                );
            }
            "erro" => {
                rig.shoot(
                    "rede",
                    scene,
                    false,
                    "Rede",
                    NAME,
                    &|p| networks(p),
                    &mut nothing,
                    &mut |koema_comp, shell, seen| {
                        let screen = seen.screen().window("Rede do monitor headless-1");
                        // a click on another, which fails
                        seen.click(screen.find("button", "Café da esquina").unwrap());
                        koema_comp.run_until(shell, "the failure", |_, _| {
                            seen.screen()
                                .window("Rede do monitor headless-1")
                                .says("Não foi possível conectar a Café da esquina")
                                .then_some(())
                        });
                    },
                );
            }
            "foco" | "foco-no-pe" | "foco-no-interruptor" => {
                let (role, target) = match scene {
                    "foco" => ("button", "Café da esquina"),
                    "foco-no-pe" => ("button", "Configurações de rede"),
                    _ => ("switch", "Wi-Fi"),
                };
                rig.shoot(
                    "rede",
                    scene,
                    role == "switch",
                    "Rede",
                    NAME,
                    &|p| networks(p),
                    &mut nothing,
                    &mut |koema_comp, shell, seen| tab_until(koema_comp, shell, seen, NAME, role, target),
                );
            }
            "lista-longa" => {
                rig.shoot(
                    "rede",
                    scene,
                    false,
                    "Rede",
                    NAME,
                    &|p| networks(p) && p.find("button", "Rede 29").is_some(),
                    &mut nothing,
                    &mut plain,
                );
            }
            "desligado" => {
                rig.shoot(
                    "rede",
                    scene,
                    false,
                    "Rede",
                    NAME,
                    &|p| p.says("Desligado"),
                    &mut nothing,
                    &mut plain,
                );
            }
            "sem-servico" => {
                rig.shoot(
                    "rede",
                    scene,
                    true,
                    "Rede",
                    NAME,
                    &|p| p.says("O serviço de rede não está rodando"),
                    &mut nothing,
                    &mut plain,
                );
            }
            "cabo" => {
                rig.shoot(
                    "rede",
                    scene,
                    false,
                    "Rede",
                    NAME,
                    &|p| p.says("Rede cabeada em uso. Nenhum aparelho de Wi-Fi"),
                    &mut nothing,
                    &mut plain,
                );
            }
            "nome-comprido" => {
                rig.shoot(
                    "rede",
                    scene,
                    false,
                    "Rede",
                    NAME,
                    &|p| {
                        networks(p)
                            && p.nodes()
                                .iter()
                                .any(|n| n.role == "button" && n.name.starts_with("Rede do escritório"))
                    },
                    &mut nothing,
                    &mut plain,
                );
            }
            _ => {
                rig.shoot(
                    "rede",
                    scene,
                    true,
                    "Rede",
                    NAME,
                    &|p| networks(p),
                    &mut nothing,
                    &mut plain,
                );
            }
        }
        drop(rig);
        drop(nm);
    }
}

/// The Painel do Bluetooth in its states.
#[test]
#[ignore]
fn pictures_of_the_painel_de_bluetooth_in_both_temas() {
    use crate::private_bluez::{Bluez, Connect, device};
    const NAME: &str = "Bluetooth";
    for scene in [
        "cheio",
        "lista-longa",
        "nome-comprido",
        "desligado",
        "vazio",
        "erro",
        "sem-servico",
        "foco",
        "foco-no-interruptor",
    ] {
        if std::env::var("KOEMA_SCENE").is_ok_and(|only| only != scene) {
            continue;
        }
        let runtime_dir = runtime_dir(&format!("fotos-bluetooth-{scene}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"bluetooth\", \"quick_settings\"]\n",
        );
        let system = Bus::system(&runtime_dir);
        let mut devices = vec![
            device("Fone de ouvido", "audio-headset", true, true),
            device("Teclado", "input-keyboard", true, false),
            device("Caixa de som da sala", "audio-speakers", true, false),
        ];
        match scene {
            "lista-longa" => {
                let names = [
                    ("Controle de jogo", "input-gaming"),
                    ("Mouse", "input-mouse"),
                    ("Relógio", "phone"),
                    ("Câmera", "camera-photo"),
                    ("Impressora", "printer"),
                    ("Caixa do quarto", "audio-speakers"),
                    ("Fone da academia", "audio-headset"),
                    ("Teclado de viagem", "input-keyboard"),
                ];
                devices.extend(names.iter().map(|(name, icon)| device(name, icon, true, false)));
            }
            "nome-comprido" => devices.push(device(
                "Caixa de som portátil da varanda do apartamento novo",
                "audio-speakers",
                true,
                false,
            )),
            "vazio" => devices.clear(),
            _ => {}
        }
        let power = match scene {
            "desligado" => "off",
            _ => "on",
        };
        let bluez = (scene != "sem-servico").then(|| Bluez::start(&system.address, Some(power), devices));
        if scene == "erro" {
            bluez.as_ref().unwrap().script.lock().unwrap().connect =
                Connect::Fails("br-connection-page-timeout");
        }
        let Some(mut rig) = Rig::start(&runtime_dir, &format!("bluetooth-{scene}"), None) else {
            return;
        };
        let listed = |p: &seen::Screen| p.find("button", "Teclado").is_some_and(|b| b.sensitive);
        match scene {
            "foco" | "foco-no-interruptor" => rig.shoot(
                "bluetooth",
                scene,
                scene == "foco-no-interruptor",
                "Bluetooth",
                NAME,
                &|p| listed(p),
                &mut nothing,
                &mut |koema_comp, shell, seen| {
                    let (role, target) = match scene {
                        "foco" => ("button", "Caixa de som da sala"),
                        _ => ("switch", "Bluetooth"),
                    };
                    tab_until(koema_comp, shell, seen, NAME, role, target)
                },
            ),
            "desligado" => rig.shoot(
                "bluetooth",
                scene,
                false,
                "Bluetooth",
                NAME,
                &|p| p.says("Desligado"),
                &mut nothing,
                &mut plain,
            ),
            "sem-servico" => rig.shoot(
                "bluetooth",
                scene,
                true,
                "Bluetooth",
                NAME,
                &|p| p.says("O serviço de Bluetooth não está rodando"),
                &mut nothing,
                &mut plain,
            ),
            "vazio" => rig.shoot(
                "bluetooth",
                scene,
                false,
                "Bluetooth",
                NAME,
                &|p| p.find("switch", "Bluetooth").is_some_and(|s| s.chosen),
                &mut nothing,
                &mut plain,
            ),
            "erro" => rig.shoot(
                "bluetooth",
                scene,
                false,
                "Bluetooth",
                NAME,
                &|p| listed(p),
                &mut nothing,
                &mut |koema_comp, shell, seen| {
                    let screen = seen.screen().window("Bluetooth do monitor headless-1");
                    seen.click(screen.find("button", "Teclado").unwrap());
                    koema_comp.run_until(shell, "the error", |_, _| {
                        seen.screen()
                        .window("Bluetooth do monitor headless-1")
                        .says("Não foi possível conectar a Teclado. Deixe-o ligado e perto, e tente de novo.")
                        .then_some(())
                    });
                },
            ),
            "nome-comprido" => rig.shoot(
                "bluetooth",
                scene,
                false,
                "Bluetooth",
                NAME,
                &|p| {
                    listed(p)
                        && p.nodes()
                            .iter()
                            .any(|n| n.role == "button" && n.name.starts_with("Caixa de som portátil"))
                },
                &mut nothing,
                &mut plain,
            ),
            "lista-longa" => rig.shoot(
                "bluetooth",
                scene,
                false,
                "Bluetooth",
                NAME,
                &|p| listed(p) && p.find("button", "Teclado de viagem").is_some(),
                &mut nothing,
                &mut plain,
            ),
            _ => rig.shoot(
                "bluetooth",
                scene,
                true,
                "Bluetooth",
                NAME,
                &|p| listed(p),
                &mut nothing,
                &mut plain,
            ),
        }
        drop(rig);
        drop(bluez);
    }
}

/// The Painel de mídia in its states.
#[test]
#[ignore]
fn pictures_of_the_painel_de_midia_in_both_temas() {
    use crate::fake_player::{FakePlayer, State, song};
    use glib::variant::ToVariant;
    const NAME: &str = "Mídia";
    for scene in [
        "completo",
        "sem-capa",
        "pausado",
        "titulo-comprido",
        "sem-botoes",
        "nenhum-tocador",
        "foco",
    ] {
        if std::env::var("KOEMA_SCENE").is_ok_and(|only| only != scene) {
            continue;
        }
        let runtime_dir = runtime_dir(&format!("fotos-midia-{scene}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"media\", \"quick_settings\"]\n",
        );
        let cover = runtime_dir.join("capa.png");
        write_cover(&cover, 320);
        let bus = Bus::start(&format!("fotos-midia-{scene}"));
        let (title, artists) = match scene {
            "titulo-comprido" => (
                "Uma canção de nome tão comprido que não cabe numa linha só do Painel",
                &["Banda de Exemplo e Seus Convidados Especiais", "Outra Pessoa"][..],
            ),
            _ => ("Maré Alta", &["Banda de Exemplo", "Convidada"][..]),
        };
        let mut state = State {
            can_go_previous: scene != "sem-botoes",
            can_go_next: scene != "sem-botoes",
            can_pause: scene != "sem-botoes",
            ..song(
                title,
                artists,
                if scene == "pausado" { "Paused" } else { "Playing" },
            )
        };
        if scene != "sem-capa" {
            state.metadata.insert(
                "mpris:artUrl".to_owned(),
                format!("file://{}", cover.display()).to_variant(),
            );
        }
        let player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
        let Some(mut rig) = Rig::start(&runtime_dir, &format!("midia-{scene}"), Some(&bus)) else {
            return;
        };
        let text = format!("{title} – {}", artists.join(", "));
        // the Widget's button is named by the title it shows, cut
        let widget_name = rig.koema_comp.run_until(&mut rig.shell, "the Widget", |_, _| {
            island_window(&rig.seen.screen(), "main", "headless-1")
                .all("button")
                .into_iter()
                .find(|button| {
                    let shown = button.name.trim_end_matches('…');
                    !shown.is_empty() && text.starts_with(shown)
                })
                .map(|button| button.name.clone())
        });
        let with_cover =
            |p: &seen::Screen| p.find("image", "Capa").is_some() || p.find("image", "Sem capa").is_some();
        if scene == "nenhum-tocador" {
            // the player goes with the Painel open: the picture is of what is left
            rig.open(&widget_name);
            player.quit();
            rig.koema_comp.run_until(&mut rig.shell, "no player", |_, _| {
                painel_of(&rig.seen, NAME).says("Nenhum tocador").then_some(())
            });
            rig.koema_comp.idle(&mut rig.shell);
            let name_of = |tema: &str, plumagem: &str| format!("midia-{tema}-{plumagem}-{scene}");
            // one look at a time, as the others: the Painel is already open, so only this Tema
            for (tema, scheme, background, image) in COMBINATIONS {
                choose_scheme(&rig.config, scheme);
                std::fs::write(
                    rig.config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n",
                        rig.wallpapers.join(image).display()
                    ),
                )
                .unwrap();
                rig.koema_comp.state.load_config(&rig.config);
                rig.koema_comp.idle(&mut rig.shell);
                let name = name_of(tema, background);
                rig.koema_comp
                    .picture(&mut rig.shell, &mut rig.camera, &name, |k, s| {
                        k.panel_with_the_keyboard(s).is_some()
                    });
                rig.write_places(&name, NAME);
            }
            drop(rig);
            drop(player);
            continue;
        }
        let mut focus = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, seen: &Seen| {
            if scene == "foco" {
                tab_until(koema_comp, shell, seen, NAME, "button", "Próxima");
            }
        };
        rig.shoot(
            "midia",
            scene,
            matches!(scene, "completo" | "titulo-comprido"),
            &widget_name,
            NAME,
            &|p| with_cover(p) && p.says(title),
            &mut nothing,
            &mut focus,
        );
        drop(rig);
        drop(player);
        drop(bus);
    }
}

/// The Painel das notificações in its states.
#[test]
#[ignore]
fn pictures_of_the_painel_de_notificacoes_in_both_temas() {
    const NAME: &str = "Notificações";
    const OWNER: &str = "org.freedesktop.Notifications";
    // nothing here is from this machine: these are the texts of the pictures
    const SUMMARIES: [&str; 12] = [
        "Mensagem nova",
        "Baixado: relatório.pdf",
        "Reunião em 10 minutos",
        "Atualização disponível",
        "Bateria em 20%",
        "Pendrive conectado",
        "Captura salva",
        "Um título de notificação bem longo, que passa da largura do Painel e precisa ser cortado",
        "Impressão concluída",
        "Backup terminado",
        "Nova versão do aplicativo",
        "Lembrete",
    ];
    for (scene, count) in [
        ("cheio", 3),
        ("lista-longa", 12),
        ("vazio", 0),
        ("nao-perturbe", 3),
        ("nome-comprido", 8),
    ] {
        if std::env::var("KOEMA_SCENE").is_ok_and(|only| only != scene) {
            continue;
        }
        let runtime_dir = runtime_dir(&format!("fotos-notificacoes-{scene}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"notifications\", \"do_not_disturb\", \"quick_settings\"]\n",
        );
        let bus = Bus::start(&format!("fotos-notificacoes-{scene}"));
        let probe = bus.connect();
        let Some(mut rig) = Rig::start(&runtime_dir, &format!("notificacoes-{scene}"), Some(&bus)) else {
            return;
        };
        rig.koema_comp
            .run_until(&mut rig.shell, "the shell answering", |k, s| {
                k.islands(s, 1).filter(|_| owner(&probe, OWNER).is_some())
            });
        // the long one is the 8th of the list: with fewer than 8 it is not sent
        let summaries: Vec<&'static str> = match scene {
            "cheio" | "nao-perturbe" => vec![SUMMARIES[0], SUMMARIES[1], SUMMARIES[2]],
            // the long title is the newest, at the top of the list
            "nome-comprido" => vec![SUMMARIES[7], SUMMARIES[0], SUMMARIES[1]],
            _ => SUMMARIES[..count.clamp(1, 12)].to_vec(),
        };
        let summaries = if scene == "vazio" {
            vec![SUMMARIES[0]]
        } else {
            summaries
        };
        for summary in summaries.iter().rev() {
            notify(&bus, summary, 500, 1);
            rig.koema_comp
                .run_until(&mut rig.shell, "its Aviso", |k, _| k.avisos_when(1));
            rig.koema_comp
                .run_until(&mut rig.shell, "its Aviso gone", |k, _| k.avisos_when(0));
        }
        let mut act: Act = match scene {
            "vazio" => Box::new(|koema_comp, shell, seen| {
                let screen = seen.screen().window("Notificações do monitor headless-1");
                seen.click(screen.find("button", "Limpar").unwrap());
                koema_comp.run_until(shell, "empty", |_, _| {
                    seen.screen()
                        .window("Notificações do monitor headless-1")
                        .says("Nenhuma notificação")
                        .then_some(())
                });
            }),
            "nao-perturbe" => Box::new(|koema_comp, shell, seen| {
                let screen = seen.screen().window("Notificações do monitor headless-1");
                // on once: the look before already turned it on, and a click would turn it off
                let switch = screen.find("switch", "Não perturbe").unwrap();
                if !switch.chosen {
                    seen.click(switch);
                }
                koema_comp.run_until(shell, "on", |_, _| {
                    seen.screen()
                        .window("Notificações do monitor headless-1")
                        .find("switch", "Não perturbe")
                        .filter(|s| s.chosen)
                        .map(|_| ())
                });
            }),
            _ => Box::new(plain),
        };
        let newest = summaries[0];
        // the Painel is opened from a Widget that is there: "vazio" has one Notificação to open
        // it by before each look, and clears it in the Painel
        let bus_ref = &bus;
        let mut before = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
            if scene == "vazio" {
                notify(bus_ref, SUMMARIES[0], 500, 1);
                koema_comp.run_until(shell, "its Aviso", |k, _| k.avisos_when(1));
                koema_comp.run_until(shell, "its Aviso gone", |k, _| k.avisos_when(0));
            }
        };
        rig.shoot(
            "notificacoes",
            scene,
            matches!(scene, "cheio"),
            "Notificações",
            NAME,
            &|p| p.says(newest) || p.says("Nenhuma notificação"),
            &mut before,
            &mut *act,
        );
        drop(rig);
        drop(probe);
        drop(bus);
    }
}

/// Where the middle of `node` is on the screen, as the Ajustes rápidos are laid out.
fn middle_of(koema_comp: &KoemaComp, shell: &ShellSupervisor, seen: &Seen, node: &seen::Node) -> (f64, f64) {
    let panel = koema_comp.panel_with_the_keyboard(shell).unwrap().geometry;
    let (x, y, width, height) = seen.extents(node);
    (
        f64::from(panel.loc.x + 12 + x + width / 2),
        f64::from(panel.loc.y + 12 + y + height / 2),
    )
}

/// The Ajustes rápidos in the states of what they hold: at rest, off, with the pointer over a
/// network and over a button of the power menu, pressed, with the keyboard on a network, on a
/// switch and on a button, and with the services gone.
#[test]
#[ignore]
fn pictures_of_the_ajustes_rapidos_states_in_both_temas() {
    use crate::private_bluez::{Bluez, device};
    use crate::private_nm::{Connect, Nm, ap};
    const NAME: &str = "Ajustes rápidos";
    for scene in [
        "repouso",
        "desligado",
        "mouse-na-lista",
        "mouse-na-energia",
        "apertado",
        "foco-na-lista",
        "foco-no-interruptor",
        "foco-na-energia",
        "mouse-no-silenciar",
        "foco-no-silenciar",
        "foco-no-volume",
        "sem-servico",
    ] {
        if std::env::var("KOEMA_SCENE").is_ok_and(|only| only != scene) {
            continue;
        }
        let runtime_dir = runtime_dir(&format!("fotos-aj-{scene}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"quick_settings\"]\n",
        );
        let system = Bus::system(&runtime_dir);
        let (off, gone) = (scene == "desligado", scene == "sem-servico");
        let sound = private_sound::Sound::start(&format!("runtime-fotos-aj-{scene}"), &["saida"])
            .expect("a private sound server");
        sound.pactl(&["set-sink-volume", "saida", "60%"]);
        let aps = vec![
            ap(b"Casa", 88, true),
            ap("Café da esquina".as_bytes(), 62, false),
            ap(b"Vizinho", 45, true),
            ap(b"Longe", 12, true),
        ];
        let saved: &[(&[u8], bool)] = &[(b"Casa", true), (b"Longe", true)];
        // the power menu's buttons work with the session service, and stand disabled without it
        let _logind = (!gone).then(|| crate::private_logind::Logind::start(&system.address));
        let nm = (!gone).then(|| Nm::start(&system.address, Some(!off), false, aps, saved));
        let devices = vec![
            device("Fone de ouvido", "audio-headset", true, true),
            device("Teclado", "input-keyboard", true, false),
        ];
        let _bluez =
            (!gone).then(|| Bluez::start(&system.address, Some(if off { "off" } else { "on" }), devices));
        let Some(mut rig) = Rig::start(&runtime_dir, &format!("ajustes-{scene}"), None) else {
            return;
        };
        if !off && !gone {
            // connected to Casa, which the Painel says, once
            nm.as_ref().unwrap().script.lock().unwrap().connect = Connect::Works;
            rig.open(NAME);
            let casa = rig.koema_comp.run_until(&mut rig.shell, "the networks", |_, _| {
                painel_of(&rig.seen, NAME)
                    .find("button", "Casa")
                    .filter(|b| b.sensitive)
                    .cloned()
            });
            if rig.seen.description(&casa) != "Conectada. com senha" {
                rig.seen.click(&casa);
            }
            rig.koema_comp.run_until(&mut rig.shell, "connected", |_, _| {
                painel_of(&rig.seen, NAME).says("Conectado a Casa").then_some(())
            });
            rig.close();
        }
        let ready = |painel: &seen::Screen| match scene {
            "desligado" => painel.says("Desligado"),
            "sem-servico" => painel.says("O serviço de Bluetooth não está rodando"),
            _ => painel.find("button", "Casa").is_some_and(|b| b.sensitive),
        };
        rig.shoot(
            "ajustes",
            scene,
            true,
            NAME,
            NAME,
            &ready,
            &mut nothing,
            &mut |koema_comp, shell, seen| {
                let node = |role: &str, name: &str| {
                    painel_of(seen, NAME)
                        .find(role, name)
                        .cloned()
                        .unwrap_or_else(|| panic!("{role} {name} in the Ajustes rápidos"))
                };
                let hover = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, at: (f64, f64)| {
                    let time = koema_comp.time();
                    koema_comp.state.pointer_motion(at.into(), time);
                    koema_comp.idle(shell);
                };
                match scene {
                    "mouse-na-lista" => {
                        let at = middle_of(koema_comp, shell, seen, &node("button", "Vizinho"));
                        hover(koema_comp, shell, at);
                    }
                    "mouse-na-energia" => {
                        let at = middle_of(koema_comp, shell, seen, &node("button", "Reiniciar"));
                        hover(koema_comp, shell, at);
                    }
                    "apertado" => {
                        let at = middle_of(koema_comp, shell, seen, &node("button", "Vizinho"));
                        hover(koema_comp, shell, at);
                        let time = koema_comp.time();
                        koema_comp
                            .state
                            .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
                        HELD.store(true, std::sync::atomic::Ordering::SeqCst);
                        koema_comp.idle(shell);
                    }
                    "foco-na-lista" => tab_until(koema_comp, shell, seen, NAME, "button", "Vizinho"),
                    "foco-no-interruptor" => tab_until(koema_comp, shell, seen, NAME, "switch", "Wi-Fi"),
                    "foco-na-energia" => tab_until(koema_comp, shell, seen, NAME, "button", "Reiniciar"),
                    "mouse-no-silenciar" => {
                        let at = middle_of(koema_comp, shell, seen, &node("button", "Silenciar"));
                        hover(koema_comp, shell, at);
                    }
                    "foco-no-silenciar" => tab_until(koema_comp, shell, seen, NAME, "button", "Silenciar"),
                    "foco-no-volume" => tab_until(koema_comp, shell, seen, NAME, "slider", "Volume"),
                    _ => {}
                }
            },
        );
    }
}

/// Lyrics made up for the pictures, on songs made up too: the first line is sung for the minute and a half
/// the pictures of a scene take, so the line sung is the same in all of them.
const SYNCED: &str = "[00:10.00]Primeiro verso de uma canção inventada\n[01:40.00]Segundo verso, que ninguém jamais cantou\n[02:10.00]Terceiro verso, também de mentira\n[02:40.00]Quarto verso, para encher a lista\n[03:10.00]Quinto e último verso inventado";
const LONG: &str = "[00:10.00]Um verso tão comprido que não cabe na Ilha nem de longe, e que por isso é cortado com reticências antes de empurrar qualquer outro Widget para fora dela\n[01:40.00]Outro";
const PLAIN: &str = "Primeiro verso de uma canção inventada\nSegundo verso, que ninguém jamais cantou\n\nTerceiro verso, também de mentira\nQuarto verso, para encher a lista";

/// The Ilha's sung line and the Painel de mídia's lyrics, and the cover that came by `https`, in
/// their states, over a web server of the test's own and a made-up player.
#[test]
#[ignore]
fn pictures_of_the_ilha_lyrics_and_covers_in_both_temas() {
    ilha_lyrics_pictures(None);
}

/// The scenes of the lyrics in English and in Spanish: the catalogues are compiled into a folder of
/// the test, which the Shell reads through `KOEMA_LOCALE_DIR`.
#[test]
#[ignore]
fn pictures_of_the_ilha_lyrics_in_english_and_spanish() {
    let mo = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("letras-mo");
    let _ = std::fs::remove_dir_all(&mo);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let made = std::process::Command::new("sh")
        .arg(root.join("scripts/po.sh"))
        .arg("mo")
        .arg(&mo)
        .status()
        .unwrap();
    assert!(made.success(), "the catalogues are compiled");
    ilha_lyrics_pictures(Some(("en", &mo)));
    ilha_lyrics_pictures(Some(("es", &mo)));
}

/// What the Shell says in `language` for what the Portuguese source of a scene says.
fn said(language: Option<&str>, text: &str) -> String {
    const TEXTS: [(&str, &str, &str); 2] = [
        (
            "Este programa não anuncia a letra, e a busca na internet está desligada.",
            "This program does not announce the lyrics, and the internet lookup is off.",
            "Este programa no anuncia la letra, y la búsqueda en internet está desactivada.",
        ),
        (
            "As letras só são buscadas para músicas (com artista, de 45 s a 20 min).",
            "Lyrics are only looked for songs (with an artist, from 45 s to 20 min).",
            "Las letras solo se buscan para canciones (con artista, de 45 s a 20 min).",
        ),
    ];
    let said = TEXTS.iter().find(|(source, ..)| *source == text).map(|(_, english, spanish)| match language {
        Some("en") => *english,
        Some("es") => *spanish,
        _ => text,
    });
    said.unwrap_or(text).to_owned()
}

/// The scenes of the lyrics: in Portuguese, the source's own, all of them; in `language` (its code
/// and the folder of the catalogues), the few that show what the catalogues say.
fn ilha_lyrics_pictures(language: Option<(&str, &std::path::Path)>) {
    use crate::fake_player::{FakePlayer, song};
    use crate::stand_in::{Reply, Server};
    use glib::variant::ToVariant;
    let code = language.map(|(code, _)| code);
    // the names the accessibility tree gives the windows, in the language of the Shell
    let (name, island_of) = match code {
        None => ("Mídia", "Barra “main” da Ilha do monitor headless-1"),
        Some("en") => ("Media on monitor headless-1", "Island bar “main” on monitor headless-1"),
        Some(_) => ("Multimedia de la pantalla headless-1", "Barra “main” de la Isla de la pantalla headless-1"),
    };
    // scene, the options of media.toml, what the player announces, what the service answers
    type Answer = fn(&crate::stand_in::Seen) -> Reply;
    let found: Answer = |_| Reply::Body("application/json", json_of(SYNCED, PLAIN).into_bytes());
    let plain_found: Answer = |_| Reply::Body("application/json", json_of("", PLAIN).into_bytes());
    let nothing: Answer = |seen| match seen.path() {
        "/api/get" => Reply::Status(404),
        _ => Reply::Body("application/json", b"[]".to_vec()),
    };
    let instrumental: Answer = |_| {
        Reply::Body("application/json", br#"{"trackName":"Faixa Inventada","artistName":"Ana Inventada","duration":200,"instrumental":true}"#.to_vec())
    };
    let down: Answer = |_| Reply::Status(500);
    let slow: Answer = |_| Reply::Slow(std::time::Duration::from_secs(120), "application/json", b"[]".to_vec());
    let cover_png: Answer = |_| Reply::Body("image/png", cover_bytes(320));
    let none: Answer = |_| Reply::Status(404);
    let both = "lyrics = true\nlyrics_search = true\n";
    // forty lines, one every ten seconds: the song is stopped at 205 s, in the twentieth
    let long_text = (0..40)
        .map(|n| format!("[{:02}:{:02}.00]Verso {n:02} de uma canção inventada", n * 10 / 60, n * 10 % 60))
        .collect::<Vec<_>>()
        .join("\n");
    let scenes: Vec<(&str, String, Option<&str>, Answer, &str)> = vec![
        ("01-sincronizada-do-tocador", "lyrics = true\n".into(), Some(SYNCED), none, "Primeiro verso de uma canção inventada"),
        ("02-sincronizada-do-servico", both.into(), None, found, "Primeiro verso de uma canção inventada"),
        ("03-simples", both.into(), None, plain_found, "Primeiro verso de uma canção inventada"),
        ("04-procurando", both.into(), None, slow, "Procurando a letra…"),
        ("05-desligada-para-o-aplicativo", format!("{both}lyrics_apps = [\"tocador-de-mentira\"]\nlyrics_apps_off = [\"tocador-de-mentira\"]\n"), None, found, "As letras estão desligadas para este aplicativo (nas Configurações, na página Ilha)."),
        ("06-sem-acesso", both.into(), None, down, "Não deu para acessar o lrclib.net."),
        ("07-instrumental", both.into(), None, instrumental, "Instrumental"),
        ("08-nao-encontrada", both.into(), None, nothing, "Nenhuma letra encontrada para esta música."),
        ("09-sem-busca", "lyrics = true\n".into(), None, none, "Este programa não anuncia a letra, e a busca na internet está desligada."),
        ("10-letra-no-lugar-do-nome", format!("{both}lyrics_in_title = true\n"), None, found, "Primeiro verso de uma canção inventada"),
        ("11-capa-pela-internet", "cover = true\n".into(), None, cover_png, ""),
        ("12-capa-recusada", "cover = true\n".into(), None, cover_png, ""),
        ("13-so-para-musicas", both.into(), None, found, "As letras só são buscadas para músicas (com artista, de 45 s a 20 min)."),
        ("14-linha-comprida", "lyrics = true\n".into(), Some(LONG), none, "Um verso tão comprido que não cabe na Ilha nem de longe, e que por isso é cortado com reticências antes de empurrar qualquer outro Widget para fora dela"),
        ("15-monitor-estreito", "lyrics = true\n".into(), Some(SYNCED), none, "Primeiro verso de uma canção inventada"),
        ("17-letra-longa-no-meio", "lyrics = true\n".into(), Some(&long_text), none, "Verso 20 de uma canção inventada"),
    ];
    for (scene, toml, announced, answer, expect) in scenes {
        // in another language, the scenes with a text of the Shell's own to read
        if code.is_some() && !["02-sincronizada-do-servico", "09-sem-busca", "13-so-para-musicas"].contains(&scene) {
            continue;
        }
        let label = code.map_or_else(|| scene.to_owned(), |code| format!("{scene}-{code}"));
        if std::env::var("KOEMA_SCENE").is_ok_and(|only| only != label) {
            continue;
        }
        let expect = said(code, expect);
        let expect = expect.as_str();
        let server = Server::start(move |seen, _| answer(seen));
        let runtime_dir = runtime_dir(&format!("fotos-letras-{label}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"media\", \"quick_settings\"]\n",
        );
        std::fs::write(runtime_dir.join("config/koema/media.toml"), &toml).unwrap();
        std::fs::write(runtime_dir.join("media-server"), server.target()).unwrap();
        if let Some((code, mo)) = language {
            std::fs::write(runtime_dir.join("language"), format!("{code}\n{}\n", mo.display())).unwrap();
        }
        let bus = Bus::start(&format!("fotos-letras-{label}"));
        let mut state = song("Faixa Inventada", &["Ana Inventada"], "Playing");
        state.metadata.insert("mpris:length".to_owned(), 200_000_000i64.to_variant());
        state.position_us = 12_000_000;
        if scene == "17-letra-longa-no-meio" {
            // stopped, so that the line sung is the same in every picture
            state = song("Faixa Inventada", &["Ana Inventada"], "Paused");
            state.metadata.insert("mpris:length".to_owned(), 600_000_000i64.to_variant());
            state.position_us = 205_000_000;
        }
        if scene == "13-so-para-musicas" {
            // a jingle: shorter than a song
            state.metadata.insert("mpris:length".to_owned(), 20_000_000i64.to_variant());
        }
        if let Some(text) = announced {
            state.metadata.insert("xesam:asText".to_owned(), text.to_variant());
        }
        // a cover that came by https (the address is only judged: the server answers it), and
        // one that was refused because it is of the home network
        match scene {
            "11-capa-pela-internet" => {
                state.metadata.insert("mpris:artUrl".to_owned(), "https://203.0.113.20/capa.png".to_variant());
            }
            "12-capa-recusada" => {
                state.metadata.insert("mpris:artUrl".to_owned(), "https://192.168.1.20/capa.png".to_variant());
            }
            _ => {}
        }
        let player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
        let Some(mut rig) = Rig::start(&runtime_dir, &format!("letras-{label}"), Some(&bus)) else {
            return;
        };
        let text = "Faixa Inventada – Ana Inventada";
        let widget_name = rig.koema_comp.run_until(&mut rig.shell, "the Widget", |_, _| {
            rig.seen.screen().window(island_of)
                .all("button")
                .into_iter()
                .find(|button| {
                    // the sung line may stand in the song's name
                    !button.name.is_empty()
                        && (text.starts_with(button.name.trim_end_matches('…')) || button.name.starts_with("Primeiro verso"))
                })
                .map(|button| button.name.clone())
        });
        let want_cover = scene == "11-capa-pela-internet";
        let ready = move |p: &seen::Screen| match scene {
            "11-capa-pela-internet" => p.find("image", "Capa").is_some(),
            "12-capa-recusada" => p.find("image", "Sem capa").is_some(),
            _ => expect.is_empty() || p.says(expect),
        };
        let mut nothing_before = |_: &mut KoemaComp, _: &mut ShellSupervisor| {};
        let mut plain = |_: &mut KoemaComp, _: &mut ShellSupervisor, _: &Seen| {};
        rig.shoot("il", &label, scene == "01-sincronizada-do-tocador" && code.is_none(), &widget_name, name, &ready, &mut nothing_before, &mut plain);
        let asked = server.count();
        if scene == "12-capa-recusada" || scene == "09-sem-busca" || scene == "01-sincronizada-do-tocador" {
            assert_eq!(asked, 0, "{scene}: nothing left the machine");
        }
        if want_cover {
            assert!(asked >= 1, "the cover was asked of the server of the test");
        }
        drop(rig);
        drop(player);
        drop(bus);
    }
}

fn json_of(synced: &str, plain: &str) -> String {
    format!(
        "{{\"trackName\":\"Faixa Inventada\",\"artistName\":\"Ana Inventada\",\"duration\":200,\"instrumental\":false,\"plainLyrics\":{},\"syncedLyrics\":{}}}",
        serde_json_string(plain),
        serde_json_string(synced)
    )
}

fn serde_json_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn cover_bytes(side: u32) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("capa-letras-{}.png", std::process::id()));
    write_cover(&path, side);
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    bytes
}
