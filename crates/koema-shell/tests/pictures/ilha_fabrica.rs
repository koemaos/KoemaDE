//! The factory Ilha, as it was before the Widgets of the status joined it ("antes") and as it is
//! now ("depois"), on the three monitors a person is likely to have, in both built-in Temas over
//! the light and the dark Plumagem, in the states that change its width (a player or none, a
//! battery or none), with the text 1.5 times larger and in alto contraste.
//!
//! `KOEMA_PICTURE_SET` is the set's name, `depois` unless it says `antes`, which draws the Ilha of
//! before as a file that lists its Widgets; `KOEMA_LAYOUTS` is how many layouts of the keyboard the
//! machine has (2 unless it says 1: the Widget of the layout shows with two or more);
//! `KOEMA_MONITOR` keeps only the monitor that wide and `KOEMA_SCENE` only the scenes it names, with
//! a comma between; `KOEMA_CITY=1` has a city chosen for the weather (a made-up sky over a server
//! of the test's own, Lisbon) and puts `-cidade` after the set's name, and the weather says "Clima"
//! without it. The pictures are
//! `ilha-fabrica-<set>-<width>-<scene>-<tema>-<plumagem>.png`, and each prints a line `PHOTO` with
//! its name and where the bar is, for the crops.

use super::{
    ilha_sem_titulo::{HIGH_CONTRAST, LARGER_TEXT, LOOKS, dress},
    *,
};
use crate::{
    factory_ilha::{Factory, SONG, weather_text},
    weather_server::{Reply, Server},
    weather_widget::{LISBON, Sky, forecast_json},
};

/// The Ilha that came from the factory before the Widgets of the status joined it, as a file.
const BEFORE: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = []\n\
                      right = [\"media\", \"volume\", \"keyboard_layout\"]\n";

const MONITORS: [(i32, i32); 3] = [(1920, 1080), (1280, 800), (1024, 768)];

struct Scene {
    name: &'static str,
    media: bool,
    battery: bool,
    accessibility: &'static str,
}

/// Those with a player first: the player cannot come back once it is gone.
const SCENES: [Scene; 7] = [
    Scene {
        name: "repouso",
        media: true,
        battery: true,
        accessibility: "",
    },
    Scene {
        name: "sem-bateria",
        media: true,
        battery: false,
        accessibility: "",
    },
    Scene {
        name: "texto-grande",
        media: true,
        battery: true,
        accessibility: LARGER_TEXT,
    },
    Scene {
        name: "alto-contraste",
        media: true,
        battery: true,
        accessibility: HIGH_CONTRAST,
    },
    Scene {
        name: "sem-midia",
        media: false,
        battery: true,
        accessibility: "",
    },
    Scene {
        name: "sem-midia-sem-bateria",
        media: false,
        battery: false,
        accessibility: "",
    },
    Scene {
        name: "sem-midia-texto-grande",
        media: false,
        battery: true,
        accessibility: LARGER_TEXT,
    },
];

#[test]
#[ignore]
fn pictures_of_the_factory_ilha_in_every_state() {
    let Some(mut camera) = Camera::new() else { return };
    let set = std::env::var("KOEMA_PICTURE_SET").unwrap_or_else(|_| "depois".into());
    let before = set == "antes";
    let city = std::env::var("KOEMA_CITY").is_ok_and(|city| city == "1");
    let set = if city { format!("{set}-cidade") } else { set };
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    let layouts = std::env::var("KOEMA_LAYOUTS")
        .ok()
        .and_then(|layouts| layouts.parse().ok())
        .unwrap_or(2);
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
        let name = format!("fotos-fabrica-{set}-{layouts}-{}", size.0);
        let mut factory =
            Factory::start_full(&name, size, before.then_some(BEFORE), layouts, |runtime_dir| {
                std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
                if city {
                    std::fs::write(runtime_dir.join("config/koema/weather.toml"), LISBON).unwrap();
                }
            });
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        // the Avisos go by themselves, and what they leave is the count in the Ilha (the Ilha of
        // before has no count)
        if !before {
            factory.notices_for(3, 400);
        }
        for scene in &SCENES {
            if !wanted(scene) {
                continue;
            }
            // the Ilha of before has no battery to show or to hide
            if before && !scene.battery {
                continue;
            }
            let battery = scene.battery && !before;
            let (media, battery_shown) = (scene.media, battery);
            for (tema, scheme, background, image) in LOOKS {
                let picture = format!(
                    "ilha-fabrica-{set}-{}-{}-{}-{tema}-{background}",
                    layouts, size.0, scene.name
                );
                dress(
                    &mut factory.koema_comp,
                    &mut factory.shell,
                    &factory.config,
                    (scheme, image),
                    scene.accessibility,
                );
                factory.state(media, battery_shown);
                let seen = &factory.seen;
                factory
                    .koema_comp
                    .picture(&mut factory.shell, &mut camera, &picture, |_, _| {
                        let ilha = island_window(&seen.screen(), "main", "headless-1");
                        ilha.find("label", SONG).is_some() == media
                            && ilha.find("button", "Bateria").is_some() == battery_shown
                            && ilha.find("button", "Volume").is_some()
                            && (!city || weather_text(&ilha).is_some_and(|text| text.contains('°')))
                    });
                let bar = factory.measured().bar;
                eprintln!(
                    "PHOTO {picture} {} {} {} {}",
                    bar.loc.x, bar.loc.y, bar.size.w, bar.size.h
                );
            }
        }
    }
}

/// The factory Ilha, with the player of the long title, on monitors from one that holds it whole to
/// one that holds little of it: what the bar does when its Widgets do not fit. Pictures are
/// `ilha-nao-cabe-<set>-<width>-<tema>.png` (the Tema over the Plumagem it is made for), and each
/// prints a line `PHOTO` with its name and the Widgets it shows, in order. `KOEMA_PICTURE_SET`
/// names the set.
#[test]
#[ignore]
fn pictures_of_the_factory_ilha_that_does_not_fit_its_monitor() {
    let Some(mut camera) = Camera::new() else { return };
    let set = std::env::var("KOEMA_PICTURE_SET").unwrap_or_else(|_| "depois".into());
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    // the monitor and the text: one that holds it whole, the text larger on two that are usual, and
    // narrower monitors still
    for (size, larger) in [
        ((1280, 720), false),
        ((1280, 720), true),
        ((1024, 768), true),
        ((800, 600), false),
        ((700, 500), false),
        ((620, 440), false),
    ] {
        let text = if larger { "-texto-grande" } else { "" };
        let name = format!("fnc-{set}-{}{}", size.0, if larger { "g" } else { "" });
        let mut factory = Factory::start_full(&name, size, None, 2, |runtime_dir| {
            std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
        });
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        // the count of the Notificações is one of the last Widgets: a narrow monitor has hidden it
        if size.0 >= 800 {
            factory.notices_for(3, 400);
        }
        let seen = &factory.seen;
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the first Widget", |_, _| {
                island_window(&seen.screen(), "main", "headless-1")
                    .find("toggle button", "Área de Trabalho 1")
                    .map(drop)
            });
        // the song and the status Widgets come a moment after the first one
        std::thread::sleep(Duration::from_millis(3000));
        // the own Plumagem of each Tema
        for (tema, scheme, background, image) in [LOOKS[1], LOOKS[2]] {
            dress(
                &mut factory.koema_comp,
                &mut factory.shell,
                &factory.config,
                (scheme, image),
                if larger { LARGER_TEXT } else { "" },
            );
            let bar = factory.measured().bar;
            let picture = format!("ilha-nao-cabe-{set}-{}{text}-{tema}", size.0);
            factory
                .koema_comp
                .picture(&mut factory.shell, &mut camera, &picture, |_, _| true);
            let seen = &factory.seen;
            let ilha = island_window(&seen.screen(), "main", "headless-1");
            let mut shown: Vec<(i32, String)> = ilha
                .all("button")
                .into_iter()
                .chain(ilha.all("toggle button"))
                .map(|node| (seen.extents(node).0, node.name.clone()))
                .collect();
            shown.sort();
            let shown: Vec<String> = shown.into_iter().map(|(_, name)| name).collect();
            let title = ilha.find("label", SONG).map(|node| seen.extents(node).2);
            eprintln!(
                "PHOTO {picture} ({background}) the bar is {} px wide of {}; the song's title is {title:?} px; shows {shown:?}",
                bar.size.w, size.0
            );
        }
    }
}
