//! The Avisos hanging from the Ilha, as pictures for a person to look at, in both built-in Temas
//! over the light and the dark Plumagem, with the text 1.5 times larger and in alto contraste, on
//! a monitor of 1280x800 and one of 1024x768, with the factory Ilha: a short Notificação, a long
//! one with its buttons, the Disco conectado of a stick, two stacked, a Painel of the Ilha open
//! (the Avisos give way to it) and no Ilha on the monitor (the Aviso is in the corner). A film does
//! the Aviso born from the Ilha, the Painel taking its place, and the way back, one for each Tema.
//!
//! The clock of the animations is held still: each picture is the Aviso at rest, and each frame of
//! the film is what the compositor draws at that instant. `KOEMA_MONITOR` keeps only the monitor
//! that wide, `KOEMA_SCENE` only the scenes it names (comma between). The pictures are
//! `aviso-<width>-<scene>-<tema>-<plumagem>[-<variant>].png`, each printing a line `PHOTO` with
//! its name, where the bar of the Ilha is and where the Avisos are, for the crops; the film's
//! frames are `filme-aviso-<tema>-<NNN>.png` with a `filme-aviso-<tema>.txt` that says how long
//! each is shown.

use super::{
    ilha_sem_titulo::{HIGH_CONTRAST, LARGER_TEXT, LOOKS, dress},
    *,
};
use crate::{
    avisos_ilha::{Hung, close, notify_card},
    factory_ilha::Factory,
    ilha_teclado::KEY_ESC,
};

const MONITORS: [(i32, i32); 2] = [(1280, 800), (1024, 768)];

/// What an app says: its name, the title, the text, and the buttons (each key, then its label).
type Card = (
    (&'static str, &'static str, &'static str),
    &'static [&'static str],
);

const SHORT: Card = (
    (
        "Mensagens",
        "Ana Souza",
        "Chegando em cinco minutos, me espera na portaria.",
    ),
    &[],
);
const SECOND: Card = (
    (
        "Fotos",
        "Cópia concluída",
        "412 fotos copiadas para a pasta Imagens.",
    ),
    &[],
);
const LONG: Card = (
    (
        "Correio",
        "Reunião de planejamento do próximo trimestre amanhã às 9h30 com a equipe de produto e de design",
        "Pessoal, segue a pauta: metas do trimestre, prioridades de design, o que ficou de fora do \
         ciclo anterior e o plano de entregas. Quem não puder ir, avise até o fim do dia para \
         reorganizarmos a sala.",
    ),
    &[
        "default",
        "Abrir",
        "reply",
        "Responder",
        "snooze",
        "Adiar",
        "archive",
        "Arquivar",
    ],
);

/// The looks a scene is taken in: the accessibility settings, and what the name says of them.
const BASE: [(&str, &str); 1] = [("", "")];
const EVERY: [(&str, &str); 3] = [
    ("", ""),
    (LARGER_TEXT, "-texto-grande"),
    (HIGH_CONTRAST, "-alto-contraste"),
];

/// A scene: its name, and with which accessibility settings it is taken (those only over the
/// Temas' own Plumagem, the others over both).
struct Scene {
    name: &'static str,
    settings: &'static [(&'static str, &'static str)],
}

const NARROW_SETTINGS: [(&str, &str); 2] = [("", ""), (LARGER_TEXT, "-texto-grande")];

const SCENES: [Scene; 14] = [
    Scene {
        name: "curta",
        settings: &EVERY,
    },
    Scene {
        name: "longa-acoes",
        settings: &EVERY,
    },
    Scene {
        name: "pendrive",
        settings: &BASE,
    },
    Scene {
        name: "duas-acoes",
        settings: &BASE,
    },
    Scene {
        name: "dois",
        settings: &EVERY,
    },
    Scene {
        name: "painel-aberto",
        settings: &BASE,
    },
    Scene {
        name: "sem-ilha",
        settings: &BASE,
    },
    Scene {
        name: "estreita",
        settings: &BASE,
    },
    // the same Ilha with a long card, two buttons, an icon and three Avisos
    Scene {
        name: "estreita-longa",
        settings: &NARROW_SETTINGS,
    },
    Scene {
        name: "estreita-duas",
        settings: &BASE,
    },
    Scene {
        name: "estreita-icone",
        settings: &NARROW_SETTINGS,
    },
    Scene {
        name: "estreita-pilha",
        settings: &BASE,
    },
    Scene {
        name: "total",
        settings: &BASE,
    },
    Scene {
        name: "pilha",
        settings: &BASE,
    },
];

/// An Ilha narrower than an Aviso, and one as wide as the monitor.
const NARROW: &str = "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n";
const FULL: &str = "[[bar]]\nname = \"main\"\nwidth = \"full\"\nleft = [\"workspaces\", \"tiling\"]\n\
                    center = [\"clock\"]\nright = [\"volume\", \"notifications\"]\n";
const TWO: Card = (
    ("Calendário", "Reunião em 10 minutos", "Sala 3."),
    &["snooze", "Adiar", "reply", "Responder"],
);
const THIRD: Card = (
    (
        "Agenda",
        "Reunião em 10 minutos",
        "Sala 3, com a equipe de design.",
    ),
    &[],
);

/// [`notify_card`] with an icon of the icon theme, which an Aviso draws as its picture.
fn notify_icon(bus: &Bus, (text, actions): Card) -> std::thread::JoinHandle<(u32, gio::DBusConnection)> {
    use glib::variant::ToVariant;
    const NAME: &str = "org.freedesktop.Notifications";
    let client = bus.connect();
    std::thread::spawn(move || {
        let hints = std::collections::HashMap::from([("urgency", 1u8.to_variant())]);
        let args = (
            text.0,
            0u32,
            "mail-unread",
            text.1,
            text.2,
            actions.to_vec(),
            hints,
            0i32,
        );
        let answer = client
            .call_sync(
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
        (answer.get::<(u32,)>().unwrap().0, client)
    })
}

/// The Avisos, once there are `count`, each with its place and, hanging from the top, its origin;
/// in alto contraste they have no glass.
fn there(koema_comp: &KoemaComp, count: usize) -> Option<Vec<Hung>> {
    let hung = koema_comp.hung();
    (hung.len() == count
        && hung
            .iter()
            .all(|aviso| !aviso.from_the_top || aviso.origin.is_some()))
    .then_some(hung)
}

/// The union of the places of `avisos`, as `x,y,w,h`.
fn union(avisos: &[Hung]) -> String {
    let left = avisos.iter().map(|a| a.geometry.loc.x).min().unwrap_or(0);
    let top = avisos.iter().map(|a| a.geometry.loc.y).min().unwrap_or(0);
    let right = avisos
        .iter()
        .map(|a| a.geometry.loc.x + a.geometry.size.w)
        .max()
        .unwrap_or(0);
    let bottom = avisos
        .iter()
        .map(|a| a.geometry.loc.y + a.geometry.size.h)
        .max()
        .unwrap_or(0);
    format!("{left},{top},{},{}", right - left, bottom - top)
}

#[test]
#[ignore]
fn pictures_of_the_avisos_under_the_ilha_in_every_scene() {
    use private_udisks::{Udisks, block, block_path, drive_path, stick};
    let Some(mut camera) = Camera::new() else { return };
    let scenes = std::env::var("KOEMA_SCENE").ok();
    let wanted = |scene: &Scene| {
        scenes
            .as_deref()
            .is_none_or(|scenes| scenes.split(',').any(|name| name == scene.name))
    };
    let only: Option<i32> = std::env::var("KOEMA_MONITOR")
        .ok()
        .and_then(|width| width.parse().ok());
    for size in MONITORS
        .into_iter()
        .filter(|size| only.is_none_or(|only| only == size.0))
    {
        let mut factory = Factory::start(&format!("fotos-avisos-{}", size.0), size, None);
        let udisks = Udisks::start(&factory.system().address, Vec::new());
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        // the Ilha has its count: the Avisos are born from it
        factory.notices_for(1, 300);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "no Aviso", |k, _| there(k, 0));
        // the Shell has read UDisks2's first list, which has nothing in it
        factory.koema_comp.idle(&mut factory.shell);
        let away = (f64::from(size.0) / 2.0, f64::from(size.1) / 2.0 + 100.0);
        let mut at = 100_000u64;
        // the Ilha's own island.toml, put back after the scene that takes it away
        let island_file = factory.config.join("island.toml");
        for scene in &SCENES {
            if !wanted(scene) {
                continue;
            }
            for (tema, scheme, background, image) in LOOKS {
                // the Temas over their own Plumagem: what the accessibility settings are about
                let own = (tema == "escuro") == (background == "plumagem-escura");
                for (settings, variant) in scene.settings {
                    if !settings.is_empty() && !own {
                        continue;
                    }
                    let mut picture = format!("aviso-{}-{}-{tema}-{background}{variant}", size.0, scene.name);
                    dress(
                        &mut factory.koema_comp,
                        &mut factory.shell,
                        &factory.config,
                        (scheme, image),
                        settings,
                    );
                    let time = factory.koema_comp.time();
                    factory.koema_comp.state.pointer_motion(away.into(), time);
                    // each scene is born at an instant of its own, and photographed at rest
                    at += 10_000;
                    factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
                    let session = &factory.session;
                    // each with its app's connection: an app that left has no buttons
                    let mut sent: Vec<(u32, gio::DBusConnection)> = Vec::new();
                    let count = match scene.name {
                        "curta" | "sem-ilha" => {
                            if scene.name == "sem-ilha" {
                                std::fs::write(&island_file, "bar = []\n").unwrap();
                                factory
                                    .koema_comp
                                    .run_until(&mut factory.shell, "no Ilha", |k, s| k.islands(s, 0));
                            }
                            sent.push(notify_card(session, SHORT.0, SHORT.1, 0).join().unwrap());
                            1
                        }
                        "duas-acoes" => {
                            sent.push(notify_card(session, TWO.0, TWO.1, 0).join().unwrap());
                            1
                        }
                        "longa-acoes" => {
                            sent.push(notify_card(session, LONG.0, LONG.1, 0).join().unwrap());
                            1
                        }
                        "dois" => {
                            sent.push(notify_card(session, SHORT.0, SHORT.1, 0).join().unwrap());
                            factory
                                .koema_comp
                                .run_until(&mut factory.shell, "the first", |k, _| there(k, 1));
                            sent.push(notify_card(session, SECOND.0, SECOND.1, 0).join().unwrap());
                            2
                        }
                        "pendrive" => {
                            udisks.service.add(&drive_path("pen"), stick());
                            udisks
                                .service
                                .add(&block_path("pen1"), block("pen", "Viagem", false, false));
                            1
                        }
                        "painel-aberto" => {
                            let seen = &factory.seen;
                            let volume =
                                factory
                                    .koema_comp
                                    .run_until(&mut factory.shell, "the volume", |_, _| {
                                        island_window(&seen.screen(), "main", "headless-1")
                                            .find("button", "Volume")
                                            .cloned()
                                    });
                            seen.click(&volume);
                            factory
                                .koema_comp
                                .run_until(&mut factory.shell, "the Painel", |k, s| {
                                    k.panel_with_the_keyboard(s)
                                });
                            sent.push(notify_card(session, SHORT.0, SHORT.1, 0).join().unwrap());
                            0
                        }
                        "estreita" | "estreita-longa" | "estreita-duas" | "estreita-icone"
                        | "estreita-pilha" | "total" => {
                            let toml = if scene.name == "total" { FULL } else { NARROW };
                            std::fs::write(&island_file, toml).unwrap();
                            // the bars are made anew, and the Ilha has its count
                            let seen = &factory.seen;
                            factory.koema_comp.run_until(
                                &mut factory.shell,
                                "the Ilha with its count",
                                |k, s| {
                                    k.islands(s, 1)?;
                                    island_window(&seen.screen(), "main", "headless-1")
                                        .find("button", "Notificações")
                                        .map(drop)
                                },
                            );
                            let mut count = 1;
                            match scene.name {
                                "estreita-longa" => {
                                    sent.push(notify_card(session, LONG.0, LONG.1, 0).join().unwrap());
                                }
                                "estreita-duas" => {
                                    sent.push(notify_card(session, TWO.0, TWO.1, 0).join().unwrap());
                                }
                                "estreita-icone" => {
                                    sent.push(notify_icon(session, LONG).join().unwrap());
                                }
                                "estreita-pilha" => {
                                    for (card, shown) in [(SHORT, 1), (SECOND, 2), (LONG, 3)] {
                                        sent.push(notify_card(session, card.0, card.1, 0).join().unwrap());
                                        factory.koema_comp.run_until(
                                            &mut factory.shell,
                                            "the next Aviso",
                                            |k, _| there(k, shown),
                                        );
                                    }
                                    count = 3;
                                }
                                _ => sent.push(notify_card(session, SHORT.0, SHORT.1, 0).join().unwrap()),
                            }
                            count
                        }
                        "pilha" => {
                            for (card, shown) in [(SHORT, 1), (SECOND, 2), (THIRD, 3)] {
                                sent.push(notify_card(session, card.0, card.1, 0).join().unwrap());
                                factory
                                    .koema_comp
                                    .run_until(&mut factory.shell, "the next Aviso", |k, _| there(k, shown));
                            }
                            factory.koema_comp.idle(&mut factory.shell);
                            at += 5000;
                            factory.koema_comp.state.clock =
                                animation::Clock::Fixed(Duration::from_millis(at));
                            let output = factory.koema_comp.outputs[0].clone();
                            let three = picture.replace("-pilha-", "-pilha-tres-");
                            camera.take(&mut factory.koema_comp.state, &output, &three);
                            eprintln!(
                                "PHOTO {three} ilha=see avisos={}",
                                union(&factory.koema_comp.hung())
                            );
                            // the oldest, nearest the Ilha, goes; the others close up
                            close(&factory.session, sent[0].0);
                            factory
                                .koema_comp
                                .run_until(&mut factory.shell, "two left", |k, _| there(k, 2));
                            at += 5000;
                            factory.koema_comp.state.clock =
                                animation::Clock::Fixed(Duration::from_millis(at));
                            picture = picture.replace("-pilha-", "-pilha-depois-");
                            2
                        }
                        other => unreachable!("{other}"),
                    };
                    if count > 0 {
                        factory
                            .koema_comp
                            .run_until(&mut factory.shell, "the Avisos", |k, _| there(k, count));
                    } else {
                        // none shows over the Painel: what the Shell has to say is said by now
                        factory.koema_comp.pause(&mut factory.shell, 600);
                        assert!(factory.koema_comp.hung().is_empty(), "the Painel has the room");
                    }
                    factory.koema_comp.idle(&mut factory.shell);
                    // the clock a good while after they were born: at rest
                    at += 5000;
                    factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
                    let output = factory.koema_comp.outputs[0].clone();
                    camera.take(&mut factory.koema_comp.state, &output, &picture);
                    let bar = factory
                        .koema_comp
                        .islands(&factory.shell, 1)
                        .map(|bars| bars[0][0].geometry);
                    let hung = factory.koema_comp.hung();
                    eprintln!(
                        "PHOTO {picture} ilha={} avisos={}",
                        bar.map_or("none".into(), |bar| format!(
                            "{},{},{},{}",
                            bar.loc.x, bar.loc.y, bar.size.w, bar.size.h
                        )),
                        if hung.is_empty() {
                            "none".into()
                        } else {
                            union(&hung)
                        },
                    );
                    // all gone, the Painel closed, the Ilha back
                    if scene.name == "painel-aberto" {
                        factory.koema_comp.type_key(KEY_ESC);
                        factory
                            .koema_comp
                            .run_until(&mut factory.shell, "the Painel closed", |k, s| {
                                k.no_panel(s, None)
                            });
                        factory
                            .koema_comp
                            .run_until(&mut factory.shell, "the Aviso back", |k, _| there(k, 1));
                    }
                    if scene.name == "pendrive" {
                        udisks.service.remove(&block_path("pen1"));
                        udisks.service.remove(&drive_path("pen"));
                        factory.koema_comp.idle(&mut factory.shell);
                    }
                    for (id, _app) in &sent {
                        close(&factory.session, *id);
                    }
                    if scene.name == "pendrive" {
                        // the Aviso of the stick is the Shell's own: it goes with the drive
                        factory.koema_comp.pause(&mut factory.shell, 300);
                    }
                    if scene.name.starts_with("estreita") || matches!(scene.name, "sem-ilha" | "total") {
                        std::fs::remove_file(&island_file).unwrap();
                        let seen = &factory.seen;
                        factory
                            .koema_comp
                            .run_until(&mut factory.shell, "the factory Ilha back", |k, s| {
                                k.islands(s, 1)?;
                                island_window(&seen.screen(), "main", "headless-1")
                                    .find("button", "Volume")
                                    .map(drop)
                            });
                    }
                    factory
                        .koema_comp
                        .run_until(&mut factory.shell, "no Aviso", |k, _| there(k, 0));
                    factory.koema_comp.idle(&mut factory.shell);
                }
            }
        }
    }
}

/// The instants of a frame each 1/60 s, a little past the 333 ms an Aviso takes to be born.
const FRAMES: [u64; 22] = [
    0, 17, 33, 50, 67, 83, 100, 117, 133, 150, 167, 183, 200, 217, 233, 250, 267, 283, 300, 317, 333, 350,
];

/// A film for each Tema: an Aviso is born from the Ilha and rests, a Painel of the Ilha opens and
/// takes it back in, the Painel closes and the Aviso comes out again, and goes back into the Ilha.
/// Each frame is what the compositor draws at that instant of a clock that is held still, the top
/// of the monitor only; each is written to disk as it is drawn, and `filme-aviso-<tema>.txt` lists
/// them, each with how many seconds it is shown, for `ffmpeg`.
#[test]
#[ignore]
fn film_of_an_aviso_born_from_the_ilha_giving_way_to_a_painel_and_going_back() {
    let Some(_camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let size = (1280, 800);
    let part = Rectangle::<i32, Logical>::new((0, 0).into(), (size.0, 380).into());
    for (tema, scheme, image) in [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ] {
        let mut factory = Factory::start(&format!("filme-aviso-{tema}"), size, None);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        dress(
            &mut factory.koema_comp,
            &mut factory.shell,
            &factory.config,
            (scheme, image),
            "",
        );
        factory.notices_for(1, 300);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "no Aviso", |k, _| there(k, 0));
        factory.koema_comp.idle(&mut factory.shell);
        let away = (f64::from(size.0) / 2.0, 600.0);
        let time = factory.koema_comp.time();
        factory.koema_comp.state.pointer_motion(away.into(), time);
        let output = factory.koema_comp.outputs[0].clone();
        let mut screen = camera::Screen::new(&output);
        let mut list = String::new();
        let mut number = 0;
        let mut shoot = |koema_comp: &mut KoemaComp, screen: &mut camera::Screen, at: u64, shown: f64| {
            koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
            let frame = screen.frame(&mut koema_comp.state, false);
            let name = format!("filme-aviso-{tema}-{number:03}.png");
            number += 1;
            camera::save(
                &folder.join(&name),
                (part.size.w, part.size.h),
                &crop(&frame, size.0, part),
            );
            list += &format!("{name} {shown}\n");
        };
        let each = 1.0 / 60.0;
        let mut at = 100_000u64;
        factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
        screen.frame(&mut factory.koema_comp.state, true);
        shoot(&mut factory.koema_comp, &mut screen, at, 0.8);

        // born from the Ilha, and resting
        let app = notify_card(&factory.session, SHORT.0, SHORT.1, 0).join().unwrap();
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Aviso", |k, _| there(k, 1));
        factory.koema_comp.idle(&mut factory.shell);
        for t in FRAMES {
            shoot(&mut factory.koema_comp, &mut screen, at + t, each);
        }
        at += 2000;
        shoot(&mut factory.koema_comp, &mut screen, at, 1.2);

        // a Painel of the Ilha opens from the Widget of the Avisos, which take themselves in
        factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
        let seen = &factory.seen;
        let count = factory
            .koema_comp
            .run_until(&mut factory.shell, "the count", |_, _| {
                island_window(&seen.screen(), "main", "headless-1")
                    .find("button", "Notificações")
                    .cloned()
            });
        seen.click(&count);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Painel", |k, s| {
                k.panel_with_the_keyboard(s)
            });
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Aviso in", |k, _| there(k, 0));
        factory.koema_comp.idle(&mut factory.shell);
        for t in FRAMES {
            shoot(&mut factory.koema_comp, &mut screen, at + t, each);
        }
        at += 2000;
        shoot(&mut factory.koema_comp, &mut screen, at, 1.2);

        // the Painel closes, and goes back into its Widget before the Aviso comes out again: the
        // Shell lets the 167 ms of the Painel go by, and the clock, which is held, goes with it
        factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
        factory.koema_comp.type_key(KEY_ESC);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Painel closed", |k, s| {
                k.no_panel(s, None)
            });
        for t in &FRAMES[..11] {
            shoot(&mut factory.koema_comp, &mut screen, at + t, each);
        }
        at += 167;
        factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Aviso out", |k, _| there(k, 1));
        factory.koema_comp.idle(&mut factory.shell);
        for t in FRAMES {
            shoot(&mut factory.koema_comp, &mut screen, at + t, each);
        }
        at += 2000;
        shoot(&mut factory.koema_comp, &mut screen, at, 1.0);

        // and the Aviso goes back into the Ilha
        factory.koema_comp.state.clock = animation::Clock::Fixed(Duration::from_millis(at));
        close(&factory.session, app.0);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Aviso gone", |k, _| there(k, 0));
        factory.koema_comp.idle(&mut factory.shell);
        for t in &FRAMES[..13] {
            shoot(&mut factory.koema_comp, &mut screen, at + t, each);
        }
        at += 1000;
        shoot(&mut factory.koema_comp, &mut screen, at, 0.8);
        std::fs::write(folder.join(format!("filme-aviso-{tema}.txt")), list).unwrap();
        eprintln!("FILM {tema}: {number} frames");
    }
}
