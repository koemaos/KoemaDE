//! The gaps of the factory Ilha, for choosing the margin of `.island-center`: the Ilha on a
//! monitor of 1280 px with the player and without it, and on one of 1024 px with the text 1.5 times
//! larger, with the player and with a program on the microphone, in both Temas over their own
//! Plumagem. Each picture prints a line `PHOTO` with its name, where the bar is and its width, and
//! a line `NODE` for each Widget in it (its place in the bar and its width), for the gaps to be
//! measured. `KOEMA_PICTURE_SET` is the set's name (the margin in px, say). The microphone is the
//! private sound server's own: never this machine's.

use super::{
    ilha_sem_titulo::{LARGER_TEXT, LOOKS, dress},
    *,
};
use crate::{
    factory_ilha::{Factory, SONG},
    weather_server::{Reply, Server},
    weather_widget::{Sky, forecast_json},
};

/// A monitor, whether the text is larger, and its scenes in order: the player first, as it cannot
/// come back once it is gone; whether the player is there and whether a program records.
type Scenes = [(&'static str, bool, bool); 2];

const MONITORS: [((i32, i32), bool, Scenes); 2] = [
    (
        (1280, 720),
        false,
        [("tocador", true, false), ("sem-tocador", false, false)],
    ),
    (
        (1024, 768),
        true,
        [("tocador", true, false), ("tocador-microfone", true, true)],
    ),
];

#[test]
#[ignore]
fn pictures_and_gaps_of_the_factory_ilha() {
    let Some(mut camera) = Camera::new() else { return };
    let set = std::env::var("KOEMA_PICTURE_SET").unwrap_or_else(|_| "28".into());
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    let only = std::env::var("KOEMA_SCENE").ok();
    for (size, larger, scenes) in MONITORS {
        if only
            .as_deref()
            .is_some_and(|only| scenes.iter().all(|scene| scene.0 != only))
        {
            continue;
        }
        let name = format!("fotos-vaos-{set}-{}", size.0);
        let mut factory = Factory::start_full(&name, size, None, 2, |runtime_dir| {
            std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
        });
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        factory.notices_for(3, 400);
        for (scene, media, microphone) in scenes {
            if only.as_deref().is_some_and(|only| only != scene) {
                continue;
            }
            for (tema, scheme, _, image) in [LOOKS[1], LOOKS[2]] {
                dress(
                    &mut factory.koema_comp,
                    &mut factory.shell,
                    &factory.config,
                    (scheme, image),
                    if larger { LARGER_TEXT } else { "" },
                );
                factory.state(media, true);
                // a recorder for each picture: the one of the Tema before may have gone
                let recorder = microphone.then(|| factory.sound.record("Firefox", "mic", &[]));
                if microphone {
                    let seen = &factory.seen;
                    factory
                        .koema_comp
                        .run_until(&mut factory.shell, "the privacy Widget", |_, _| {
                            island_window(&seen.screen(), "main", "headless-1")
                                .find("button", "Privacidade")
                                .map(drop)
                        });
                }
                let bar = factory.measured().bar;
                let picture = format!("ilha-vaos-{set}-{}-{scene}-{tema}", size.0);
                factory
                    .koema_comp
                    .picture(&mut factory.shell, &mut camera, &picture, |_, _| true);
                eprintln!(
                    "PHOTO {picture} {} {} {} {}",
                    bar.loc.x, bar.loc.y, bar.size.w, bar.size.h
                );
                let seen = &factory.seen;
                let ilha = island_window(&seen.screen(), "main", "headless-1");
                let mut nodes: Vec<_> = ilha
                    .all("button")
                    .into_iter()
                    .chain(ilha.all("toggle button"))
                    .chain(ilha.find("label", SONG))
                    .map(|node| {
                        let (x, _, w, _) = seen.extents(node);
                        (x, w, node.name.clone())
                    })
                    .collect();
                nodes.sort();
                for (x, w, name) in nodes {
                    eprintln!("NODE {picture} {x} {w} {name}");
                }
                if let Some(recorder) = recorder {
                    factory.sound.stop_player(recorder);
                }
            }
        }
    }
}

/// On how narrow a monitor the first Widget of the factory Ilha (the Áreas de Trabalho) stops being
/// whole in the bar: for each width, the bar's width and what leaves it. The Ilha of before the
/// order changed is `KOEMA_OLD_ORDER=1`.
#[test]
#[ignore]
fn where_the_first_widget_of_the_factory_ilha_goes() {
    let old = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\n\
               right = [\"weather\", \"network\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\"]\n";
    let old_order = std::env::var("KOEMA_OLD_ORDER").is_ok_and(|v| v == "1");
    let set = std::env::var("KOEMA_PICTURE_SET").unwrap_or_else(|_| "28".into());
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    for width in [260, 200, 180, 160, 140, 120, 100] {
        let size = (width, 400);
        let name = format!("vao-prim-{set}-{width}");
        let mut factory = Factory::start_full(&name, size, old_order.then_some(old), 2, |runtime_dir| {
            std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
        });
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        let seen = &factory.seen;
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the first Widget", |_, _| {
                island_window(&seen.screen(), "main", "headless-1")
                    .find("toggle button", "Área de Trabalho 1")
                    .map(drop)
            });
        std::thread::sleep(Duration::from_millis(3000));
        let bar = factory.measured();
        let ilha = factory.ilha();
        let first = ilha
            .find("toggle button", "Área de Trabalho 1")
            .map(|node| factory.seen.extents(node));
        eprintln!(
            "FIRST {set} old_order={old_order} monitor={width} bar={} first={first:?} cut={:?}",
            bar.bar.size.w,
            factory.cut(bar)
        );
    }
}

/// On how narrow a monitor each Widget of the factory Ilha, with the player, the battery and three
/// Avisos, goes: the Widgets the bar shows at each width, the last ones leaving first.
/// `KOEMA_OLD_ORDER=1` is the Ilha of before the order changed.
#[test]
#[ignore]
fn where_the_last_widgets_of_the_factory_ilha_go() {
    let old = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\n\
               right = [\"weather\", \"network\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\"]\n";
    let old_order = std::env::var("KOEMA_OLD_ORDER").is_ok_and(|v| v == "1");
    let set = std::env::var("KOEMA_PICTURE_SET").unwrap_or_else(|_| "28".into());
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    let widths: Vec<i32> = std::env::var("KOEMA_WIDTHS")
        .unwrap_or_else(|_| "920,900,880,860,840,820,800,780,760,740,720,700,680,660,640".into())
        .split(',')
        .map(|width| width.parse().unwrap())
        .collect();
    for width in widths {
        let size = (width, 500);
        let name = format!("vao-ult-{set}-{width}");
        let mut factory = Factory::start_full(&name, size, old_order.then_some(old), 2, |runtime_dir| {
            std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
        });
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        quiet_notices(&mut factory, 3);
        std::thread::sleep(Duration::from_millis(3000));
        let bar = factory.measured();
        let ilha = factory.ilha();
        let shown: Vec<String> = [
            "Área de Trabalho 1",
            "Tiling desligado",
            "Anterior",
            "Clima",
            "Rede",
            "Volume",
            "Bateria",
            "br",
            "Notificações",
        ]
        .into_iter()
        .filter(|name| {
            ilha.find("button", name)
                .or_else(|| ilha.find("toggle button", name))
                .is_some()
        })
        .map(str::to_owned)
        .collect();
        let title = ilha.find("label", SONG).map(|node| factory.seen.extents(node).2);
        eprintln!(
            "LAST {set} old_order={old_order} monitor={width} bar={} title={title:?} shown={shown:?}",
            bar.bar.size.w
        );
    }
}

/// `count` Avisos sent, without waiting for their count to show: on a narrow monitor the bell is
/// the Widget that is hidden. The song is waited for.
fn quiet_notices(factory: &mut Factory, count: usize) {
    let probe = factory.session.connect();
    factory.koema_comp.run_until(
        &mut factory.shell,
        "the shell answering Notificações",
        |_, _| owner(&probe, "org.freedesktop.Notifications").map(drop),
    );
    let sent: Vec<_> = (0..count)
        .map(|_| notify(&factory.session, "Teste", 400, 1))
        .collect();
    let seen = &factory.seen;
    factory
        .koema_comp
        .run_until(&mut factory.shell, "the song", |_, _| {
            island_window(&seen.screen(), "main", "headless-1")
                .find("label", SONG)
                .map(drop)
        });
    for sent in sent {
        sent.join().unwrap();
    }
}
