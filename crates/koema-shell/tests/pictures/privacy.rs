//! The privacy Widget of the Ilha and its Painel, in both built-in Temas over the light and the dark
//! papel de parede: only the microphone, only the camera, only the screen, the three at once, two
//! programs on one device, a name too long for the Painel, a program with no icon, and nobody
//! using anything; also the text 1.5 times larger and the high contrast. The programs are made up,
//! and nothing here touches a real microphone, camera or screen: the microphone's recorders are
//! streams of a private sound server, the camera's graph is what the test writes, and the screen
//! is Koema Comp's own word.
//!
//! Each state is two pictures: `privacidade-<state>-ilha-<tema>-<papel>` with the Painel closed
//! and `privacidade-<state>-painel-<tema>-<papel>` with it open.

use koema_shell::privacy::{Uses, Who};

use super::*;
use crate::{
    camera::Camera,
    privacy_widget::{Scene, captured, ilha, link, node, painel, released, widget},
};
use serde_json::json;

const KEY_ESC: u32 = 1;

/// The Ilha the pictures are taken of: the Widget among the ones it has for neighbours.
const ILHA: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"clock\"]\n\
                    right = [\"privacy\", \"volume\", \"quick_settings\"]\n";

/// A made-up program: its name, and the icon it names ("" for none).
type Program = (&'static str, &'static str);

/// What is in use, and by whom.
struct Condition {
    name: &'static str,
    microphone: &'static [Program],
    camera: &'static [Program],
    screen: bool,
}

const RECORDER: Program = ("Gravador de aulas", "audio-input-microphone");
const CALL: Program = ("Videochamada", "applications-internet");
const STUDIO: Program = ("Estúdio de transmissão", "applications-multimedia");

const STATES: [Condition; 7] = [
    Condition {
        name: "microfone",
        microphone: &[RECORDER],
        camera: &[],
        screen: false,
    },
    Condition {
        name: "camera",
        microphone: &[],
        camera: &[CALL],
        screen: false,
    },
    Condition {
        name: "tela",
        microphone: &[],
        camera: &[],
        screen: true,
    },
    Condition {
        name: "tudo",
        microphone: &[CALL, ("Anotador de voz", "")],
        camera: &[CALL],
        screen: true,
    },
    Condition {
        name: "dois-aplicativos",
        microphone: &[RECORDER, CALL],
        camera: &[CALL, STUDIO],
        screen: false,
    },
    Condition {
        name: "nome-comprido",
        // a client name of a recorder has its limit in libpulse's own; the camera's stream has none
        microphone: &[(
            "Gravador de entrevistas de nome muito comprido para a linha",
            "audio-input-microphone",
        )],
        camera: &[(
            "Videochamada com um nome de aplicativo que não cabe na linha do Painel de jeito nenhum",
            "",
        )],
        screen: false,
    },
    Condition {
        name: "sem-icone",
        // ASCII: the private server's programs run in the C locale, which refuses a name with accents
        microphone: &[("Aplicativo sem icone", "")],
        camera: &[("Outro sem ícone", "")],
        screen: false,
    },
];

/// The Temas and the papel to picture them over.
const COMBINATIONS: [(&str, &str, &str, &str); 4] = [
    (
        "escuro",
        "dark",
        "papel-claro",
        "koema-plumagem-claro-3840x2160.png",
    ),
    (
        "escuro",
        "dark",
        "papel-escuro",
        "koema-plumagem-escuro-3840x2160.png",
    ),
    (
        "claro",
        "light",
        "papel-claro",
        "koema-plumagem-claro-3840x2160.png",
    ),
    (
        "claro",
        "light",
        "papel-escuro",
        "koema-plumagem-escuro-3840x2160.png",
    ),
];

/// What the Shell makes of a program: the rule of the Painel do volume, which cuts a long name.
fn who((name, icon): Program) -> Who {
    let stream = koema_shell::volume::Stream {
        name: Some(name),
        icon_name: (!icon.is_empty()).then_some(icon),
        ..Default::default()
    };
    let (name, icon) = koema_shell::volume::who(stream);
    Who { name, icon }
}

impl Condition {
    /// What the Widget says of it.
    fn spoken(&self) -> String {
        Uses {
            microphone: Some(self.microphone.iter().copied().map(who).collect()),
            camera: Some(self.camera.iter().copied().map(who).collect()),
            screen: Some(self.screen),
        }
        .spoken()
    }
}

/// The ids of the camera's graph for the program `n` of the camera: its stream and its link.
fn ids(n: usize) -> (u32, u32) {
    (100 + 2 * n as u32, 101 + 2 * n as u32)
}

/// Puts what `state` says in use, in the Shell's sources; the numbers of the recorders to stop.
fn begin(scene: &mut Scene, state: &Condition) -> Vec<usize> {
    let mut players = Vec::new();
    for (name, icon) in state.microphone {
        let property = format!("application.icon_name={icon}");
        let properties: Vec<&str> = (!icon.is_empty())
            .then_some(property.as_str())
            .into_iter()
            .collect();
        players.push(scene.sound.record(name, "mic", &properties));
        // the server lists them in the order it got them: each one is waited for before the next
        // starts, or two programs started at once may be listed either way round
        let said = who((name, icon)).name;
        scene.until("the recorder said", |seen| {
            widget(seen).filter(|button| seen.description(button).contains(&said))
        });
    }
    if !state.camera.is_empty() {
        let mut objects = vec![node(
            11,
            "Video/Source",
            json!({ "node.name": "camera", "media.role": "Camera" }),
        )];
        for (n, (name, icon)) in state.camera.iter().enumerate() {
            let (stream, wire) = ids(n);
            let icon = if icon.is_empty() {
                json!({})
            } else {
                json!({ "application.icon-name": icon })
            };
            let mut props = json!({ "application.name": name });
            props
                .as_object_mut()
                .unwrap()
                .extend(icon.as_object().unwrap().clone());
            objects.push(node(stream, "Stream/Input/Video", props));
            objects.push(link(wire, 11, stream, "active"));
        }
        scene.graph(&objects);
    }
    if state.screen {
        captured(scene);
    }
    players
}

/// Takes it all away again: the recorders stop, the links go, the screen is not captured.
fn end(scene: &mut Scene, state: &Condition, players: Vec<usize>) {
    for player in players {
        scene.sound.stop_player(player);
    }
    let gone: Vec<_> = (0..state.camera.len())
        .flat_map(|n| {
            let (stream, wire) = ids(n);
            [
                json!({ "id": wire, "info": null }),
                json!({ "id": stream, "info": null }),
            ]
        })
        .collect();
    if !gone.is_empty() {
        scene.graph(&gone);
    }
    released(scene);
    scene.until("the Widget gone", |seen| widget(seen).is_none().then_some(()));
}

/// Saves the appearance of `combination`, with `extra` as more of the file.
fn look(scene: &mut Scene, (_, scheme, _, image): (&str, &str, &str, &str), extra: &str) {
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let config = scene.runtime_dir.join("config/koema");
    choose_scheme(&config, scheme);
    std::fs::write(
        config.join("appearance.toml"),
        format!(
            "[wallpaper]\nimage = \"{}\"\n{extra}",
            wallpapers.join(image).display()
        ),
    )
    .unwrap();
    scene.koema_comp.state.load_config(&config);
    scene.koema_comp.idle(&mut scene.shell);
}

/// A picture of the whole monitor, named for the state and the combination.
fn shoot(
    scene: &mut Scene,
    camera: &mut Camera,
    (state, what): (&str, &str),
    (tema, _, papel, _): (&str, &str, &str, &str),
    painel_open: bool,
) {
    let name = format!("privacidade-{state}-{what}-{tema}-{papel}");
    scene
        .koema_comp
        .picture(&mut scene.shell, camera, &name, |k, s| match painel_open {
            true => k.panel_with_the_keyboard(s).is_some(),
            false => k.no_panel(s, None).is_some(),
        });
}

fn close_painel(scene: &mut Scene) {
    scene.koema_comp.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel closed", |k, s| k.no_panel(s, None));
}

/// Puts `state` in use and pictures the Ilha, then the Painel.
fn picture_state(
    scene: &mut Scene,
    camera: &mut Camera,
    state: &Condition,
    combination: (&str, &str, &str, &str),
) {
    let players = begin(scene, state);
    let spoken = state.spoken();
    scene.until("the Widget says it", |seen| {
        widget(seen).filter(|button| seen.description(button).replace('\n', " ") == spoken)
    });
    scene.koema_comp.idle(&mut scene.shell);
    shoot(scene, camera, (state.name, "ilha"), combination, false);
    scene.open();
    scene.koema_comp.idle(&mut scene.shell);
    shoot(scene, camera, (state.name, "painel"), combination, true);
    close_painel(scene);
    end(scene, state, players);
}

/// Nobody: the Painel stays open after the last program stops, and says so; the Ilha has no Widget.
fn picture_nobody(scene: &mut Scene, camera: &mut Camera, name: &str, combination: (&str, &str, &str, &str)) {
    let state = &STATES[0];
    let players = begin(scene, state);
    scene.until("the Widget", widget);
    scene.open();
    for player in players {
        scene.sound.stop_player(player);
    }
    scene.until("the Painel saying nobody", |seen| {
        painel(seen)
            .says("Nenhum aplicativo está usando o microfone.")
            .then_some(())
    });
    scene.koema_comp.idle(&mut scene.shell);
    shoot(scene, camera, (name, "painel"), combination, true);
    close_painel(scene);
    scene.until("no Widget", |seen| widget(seen).is_none().then_some(()));
    scene.koema_comp.idle(&mut scene.shell);
    shoot(scene, camera, (name, "ilha"), combination, false);
}

fn start(name: &str, camera: bool) -> Option<Scene> {
    let mut scene = Scene::start(name, ILHA, camera)?;
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
    Some(scene)
}

#[test]
#[ignore]
fn pictures_of_the_privacy_widget_and_its_painel_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let Some(mut scene) = start("fotos-privacidade", true) else {
        return;
    };
    // one state alone, to look at it while it is being drawn
    let only = std::env::var("KOEMA_SCENE").ok();
    let combo = std::env::var("KOEMA_COMBO").ok();
    for combination in COMBINATIONS.into_iter().filter(|(tema, _, papel, _)| {
        combo
            .as_deref()
            .is_none_or(|only| only == format!("{tema}-{papel}"))
    }) {
        look(&mut scene, combination, "");
        for state in STATES.iter().filter(|state| {
            only.as_deref()
                .is_none_or(|only| only.split(',').any(|name| name == state.name))
        }) {
            picture_state(&mut scene, &mut camera, state, combination);
        }
        if only
            .as_deref()
            .is_none_or(|only| only.split(',').any(|name| name == "ninguem"))
        {
            picture_nobody(&mut scene, &mut camera, "ninguem", combination);
        }
    }
}

/// The text 1.5 times larger and the high contrast, in both Temas over the papel each is made for.
#[test]
#[ignore]
fn pictures_of_the_privacy_widget_with_larger_text_and_high_contrast() {
    let Some(mut camera) = Camera::new() else { return };
    let Some(mut scene) = start("fotos-privacidade-extras", true) else {
        return;
    };
    let tudo = STATES.iter().find(|state| state.name == "tudo").unwrap();
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        for (extra, name) in [
            ("\n[accessibility]\ntext_scale = 1.5\n", "texto-grande"),
            ("\n[accessibility]\nhigh_contrast = true\n", "alto-contraste"),
        ] {
            look(&mut scene, combination, extra);
            let named = Condition {
                name: Box::leak(format!("tudo-{name}").into_boxed_str()),
                microphone: tudo.microphone,
                camera: tudo.camera,
                screen: tudo.screen,
            };
            picture_state(&mut scene, &mut camera, &named, combination);
            let alone = Condition {
                name: Box::leak(format!("microfone-{name}").into_boxed_str()),
                ..STATES[0]
            };
            picture_state(&mut scene, &mut camera, &alone, combination);
            let nobody = format!("ninguem-{name}");
            picture_nobody(&mut scene, &mut camera, &nobody, combination);
        }
    }
}

/// The camera cannot be seen (no `pw-dump`): the Painel says so, with a program on the microphone.
#[test]
#[ignore]
fn pictures_of_the_privacy_painel_with_the_camera_out_of_sight() {
    let Some(mut camera) = Camera::new() else { return };
    let Some(mut scene) = start("fotos-privacidade-cega", false) else {
        return;
    };
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        look(&mut scene, combination, "");
        let state = Condition {
            name: "camera-fora-de-vista",
            ..STATES[0]
        };
        let players = begin(&mut scene, &state);
        scene.until("the Widget", widget);
        scene.open();
        scene.until("the camera out of sight", |seen| {
            painel(seen)
                .says("Não dá para ver a câmera agora: o PipeWire não responde.")
                .then_some(())
        });
        scene.koema_comp.idle(&mut scene.shell);
        shoot(
            &mut scene,
            &mut camera,
            ("camera-fora-de-vista", "painel"),
            combination,
            true,
        );
        close_painel(&mut scene);
        end(&mut scene, &state, players);
    }
    let _ = ilha;
}
