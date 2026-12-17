//! The weather Widget of the Ilha and its Painel, in both built-in Temas over the light and the
//! dark Plumagem: the Painel with the forecast of every sky the service can say (day and night,
//! every family of conditions, a temperature below zero and one of three figures in °F, a city
//! with a long name), the search for a city with several results and with none, and the Widget and
//! the Painel with no city, with the forecast on its way, with no connection, with the service
//! down or asking to be left alone, and with a forecast that is old; then the text 1.5 times
//! larger and the high contrast. The server is the test's own, so the cities and the skies are
//! made up and nothing leaves the machine.
//!
//! Each state is two pictures: `clima-<estado>-painel-<tema>-<plumagem>` with the Painel open, and
//! `clima-<estado>-ilha-<tema>-<plumagem>` with it closed, the Ilha as it is when a person is not
//! looking at the Painel. Beside the picture of a Painel is its `.lugares`: where each label of it
//! is, for the contrast to be measured.

use super::*;
use crate::{
    camera::Camera,
    weather_server::Reply,
    weather_widget::{
        KEY_DOWN, LISBON, Scene, Sky, TEN_FIRST, cities_json, painel, ten_cities_json, text, widget,
    },
};

const KEY_ESC: u32 = 1;

/// What the accessibility tree leaves out of the places it gives: the Painel's content has 16 px
/// of padding (the window's own is not in the extents). Checked by drawing every place over a
/// picture.
const PADDING: i32 = 16;

/// What a state does to the Shell, with the Painel open, and what the Painel then says big.
struct Step {
    name: &'static str,
    /// Whether the picture of the Ilha, with the Painel closed, is wanted too.
    ilha: bool,
    apply: fn(&mut Scene),
}

/// The server says `sky` from now on, the Shell is made to ask again, and the Painel says
/// `expected` as the temperature.
fn becomes(scene: &mut Scene, sky: Sky, expected: &str) {
    *scene.answers.sky.lock().unwrap() = sky;
    let moved = scene.skewed + 61_000;
    scene.skew(moved);
    scene.until("the button on", |seen| {
        painel(seen)
            .find("button", "Atualizar")
            .filter(|button| button.sensitive)
            .map(|_| ())
    });
    scene.press("Atualizar");
    scene.until(expected, |seen| painel(seen).says(expected).then_some(()));
    // the row of the hours is drawn again after the temperature
    scene.a_while(Duration::from_millis(400));
}

fn sky(code: u16, day: bool, temperature: f64, hour: i64) -> Sky {
    Sky {
        code,
        day,
        temperature,
        offset: 0,
    }
    .at_local_hour(hour)
}

fn clear_day(scene: &mut Scene) {
    becomes(scene, sky(0, true, 28.0, 14), "28°C");
}

fn clear_night(scene: &mut Scene) {
    becomes(scene, sky(0, false, 14.0, 23), "14°C");
}

fn partly_cloudy(scene: &mut Scene) {
    becomes(scene, sky(2, true, 24.0, 11), "24°C");
}

fn overcast(scene: &mut Scene) {
    becomes(scene, sky(3, true, 19.0, 16), "19°C");
}

fn fog(scene: &mut Scene) {
    becomes(scene, sky(45, true, 7.0, 8), "7°C");
}

fn drizzle(scene: &mut Scene) {
    becomes(scene, sky(53, true, 12.0, 10), "12°C");
}

fn rain(scene: &mut Scene) {
    becomes(scene, sky(63, true, 17.0, 17), "17°C");
}

fn showers_at_night(scene: &mut Scene) {
    becomes(scene, sky(81, false, 16.0, 22), "16°C");
}

fn snow_below_zero(scene: &mut Scene) {
    becomes(scene, sky(73, true, -4.0, 13), "-4°C");
}

fn thunderstorm(scene: &mut Scene) {
    becomes(scene, sky(95, false, 21.0, 21), "21°C");
}

fn bitter_cold(scene: &mut Scene) {
    becomes(scene, sky(71, true, -23.0, 12), "-23°C");
}

/// The person's file says °F, and 41 °C is three figures there.
fn three_figures_in_fahrenheit(scene: &mut Scene) {
    becomes(scene, sky(0, true, 41.0, 15), "41°C");
    // before the city's table, or the key would be the city's
    let file = format!("units = \"imperial\"\n\n{LISBON}");
    std::fs::write(scene.runtime_dir.join("config/koema/weather.toml"), file).unwrap();
    scene.until("the degrees in °F", |seen| {
        painel(seen).says("106°F").then_some(())
    });
    scene.a_while(Duration::from_millis(400));
}

/// A city whose name is as long as a name gets.
fn a_long_name(scene: &mut Scene) {
    let file = LISBON
        .replace(
            "name = \"Lisboa\"",
            "name = \"Llanfairpwllgwyngyllgogerychwyrndrobwllllantysiliogogogoch\"",
        )
        .replace(
            "region = \"Distrito de Lisboa\"",
            "region = \"Ilha de Anglesey, País de Gales\"",
        )
        .replace("country = \"Portugal\"", "country = \"Reino Unido\"");
    std::fs::write(scene.runtime_dir.join("config/koema/weather.toml"), file).unwrap();
    scene.until("the name", |seen| {
        painel(seen)
            .find(
                "label",
                "Llanfairpwllgwyngyllgogerychwyrndrobwllllantysiliogogogoch",
            )
            .map(|_| ())
    });
    scene.a_while(Duration::from_millis(400));
}

/// The search for a city, with three that the service finds.
fn search_with_results(scene: &mut Scene) {
    *scene.answers.search.lock().unwrap() = Reply::Json(cities_json());
    scene.press("Mudar de cidade");
    scene.until("the field", |seen| {
        painel(seen)
            .find("text box", "Buscar cidade")
            .filter(|field| field.focused)
            .map(|_| ())
    });
    scene.type_text("lis");
    scene.until("the cities", |seen| {
        painel(seen)
            .find("list item", "Lisboa, Distrito de Lisboa, Portugal")
            .map(|_| ())
    });
    scene.a_while(Duration::from_millis(300));
}

/// The search for a city, with none that the service finds.
fn search_with_none(scene: &mut Scene) {
    *scene.answers.search.lock().unwrap() = Reply::Json(r#"{"generationtime_ms":0.3}"#.to_owned());
    scene.press("Mudar de cidade");
    scene.until("the field", |seen| {
        painel(seen)
            .find("text box", "Buscar cidade")
            .filter(|field| field.focused)
            .map(|_| ())
    });
    scene.type_text("xyzq");
    scene.until("the answer", |seen| {
        painel(seen).says("Nenhuma cidade encontrada.").then_some(())
    });
    scene.a_while(Duration::from_millis(300));
}

/// The search for a city, with the ten that it asks for, and the list walked to the eighth with the
/// arrow down: it scrolls inside the Painel.
fn search_with_ten_cities(scene: &mut Scene) {
    *scene.answers.search.lock().unwrap() = Reply::Json(ten_cities_json());
    scene.press("Mudar de cidade");
    scene.until("the field", |seen| {
        painel(seen)
            .find("text box", "Buscar cidade")
            .filter(|field| field.focused)
            .map(|_| ())
    });
    scene.type_text("sao");
    scene.until("the cities", |seen| {
        painel(seen).find("list item", TEN_FIRST).map(|_| ())
    });
    for _ in 0..7 {
        scene.type_key(KEY_DOWN);
    }
    scene.a_while(Duration::from_millis(500));
}

/// The search for a city, with a letter in the field: not yet asked for.
fn search_with_a_letter(scene: &mut Scene) {
    scene.press("Mudar de cidade");
    scene.until("the field", |seen| {
        painel(seen)
            .find("text box", "Buscar cidade")
            .filter(|field| field.focused)
            .map(|_| ())
    });
    scene.type_text("l");
    scene.a_while(Duration::from_millis(200));
}

/// The states of the Shell that has a city and a forecast, in the order they are pictured.
const WITH_A_FORECAST: [Step; 16] = [
    Step {
        name: "ceu-limpo-dia",
        ilha: true,
        apply: clear_day,
    },
    Step {
        name: "ceu-limpo-noite",
        ilha: true,
        apply: clear_night,
    },
    Step {
        name: "parcialmente-nublado",
        ilha: false,
        apply: partly_cloudy,
    },
    Step {
        name: "nublado",
        ilha: false,
        apply: overcast,
    },
    Step {
        name: "nevoeiro",
        ilha: false,
        apply: fog,
    },
    Step {
        name: "garoa",
        ilha: false,
        apply: drizzle,
    },
    Step {
        name: "chuva",
        ilha: true,
        apply: rain,
    },
    Step {
        name: "pancadas-noite",
        ilha: false,
        apply: showers_at_night,
    },
    Step {
        name: "neve-abaixo-de-zero",
        ilha: true,
        apply: snow_below_zero,
    },
    Step {
        name: "trovoada",
        ilha: false,
        apply: thunderstorm,
    },
    Step {
        name: "frio-extremo",
        ilha: true,
        apply: bitter_cold,
    },
    Step {
        name: "fahrenheit-tres-algarismos",
        ilha: true,
        apply: three_figures_in_fahrenheit,
    },
    Step {
        name: "nome-comprido",
        ilha: true,
        apply: a_long_name,
    },
    Step {
        name: "busca-varias-cidades",
        ilha: false,
        apply: search_with_results,
    },
    Step {
        name: "busca-nenhuma",
        ilha: false,
        apply: search_with_none,
    },
    Step {
        name: "busca-uma-letra",
        ilha: false,
        apply: search_with_a_letter,
    },
];

/// The Temas and the Plumagem to picture them over.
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

fn painel_is_open(scene: &Scene) -> bool {
    scene.koema_comp.panel_with_the_keyboard(&scene.shell).is_some()
}

fn close(scene: &mut Scene) {
    scene.koema_comp.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel closed", |k, s| k.no_panel(s, None));
    scene.until("the Widget closed", |seen| widget(seen).filter(|w| !w.expanded));
}

/// Where on the screen each label of the Painel is, `name<TAB>x y width height` a line, for the
/// contrast of its text to be measured against what it is over; and the Ilha, whole.
fn write_places(scene: &Scene, name: &str) {
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    let Some(panel) = scene.koema_comp.panel_with_the_keyboard(&scene.shell) else {
        return;
    };
    let geometry = panel.geometry;
    let mut lines = format!(
        "painel\t{} {} {} {}\n",
        geometry.loc.x, geometry.loc.y, geometry.size.w, geometry.size.h
    );
    let screen = painel(&scene.seen);
    // the field of the search, whose placeholder is not a label of the tree
    if let Some(field) = screen.find("text box", "Buscar cidade")
        && let Some((x, y, width, height)) = scene.seen.place(field)
    {
        lines += &format!(
            "campo\t{} {} {width} {height}\n",
            geometry.loc.x + PADDING + x,
            geometry.loc.y + PADDING + y
        );
    }
    for label in screen.all("label") {
        if label.name.is_empty() || label.name.chars().count() > 80 {
            continue;
        }
        if let Some((x, y, width, height)) = scene.seen.place(label) {
            lines += &format!(
                "{}\t{} {} {width} {height}\n",
                label.name.replace('\n', " "),
                geometry.loc.x + PADDING + x,
                geometry.loc.y + PADDING + y
            );
        }
    }
    std::fs::write(folder.join(format!("{name}.lugares")), lines).unwrap();
}

/// A picture of the whole monitor, named for the state and the combination.
fn shoot(
    scene: &mut Scene,
    camera: &mut Camera,
    (state, what): (&str, &str),
    (tema, _, plumagem, _): (&str, &str, &str, &str),
) {
    let name = format!("clima-{state}-{what}-{tema}-{plumagem}");
    let open = what == "painel";
    scene
        .koema_comp
        .picture(&mut scene.shell, camera, &name, |k, s| match open {
            true => k.panel_with_the_keyboard(s).is_some(),
            false => k.no_panel(s, None).is_some(),
        });
    // a rule of the Tema that is not read would show as a faixa de erros over the picture
    assert!(
        scene.koema_comp.no_error_strip(),
        "{name}: a faixa de erros is on the screen"
    );
    if open {
        write_places(scene, &name);
    }
}

/// Drives the Shell to `state` and pictures it with the Painel open, and then with it closed.
fn picture_state(
    scene: &mut Scene,
    camera: &mut Camera,
    state: &Step,
    combination: (&str, &str, &str, &str),
) {
    if !painel_is_open(scene) {
        scene.open();
    }
    (state.apply)(scene);
    scene.koema_comp.idle(&mut scene.shell);
    shoot(scene, camera, (state.name, "painel"), combination);
    close(scene);
    if state.ilha {
        shoot(scene, camera, (state.name, "ilha"), combination);
    }
}

/// The monitor with its wallpaper over, the Shell ready.
fn ready(scene: &mut Scene) {
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
}

const WIDGETS: &str = "\"workspaces\", \"clock\", \"quick_settings\"";

/// The Ilha with the weather in the middle of its Widgets, in the sky `sky`.
fn scene(name: &str, toml: Option<&str>, sky: Sky, first: Option<Reply>) -> Scene {
    Scene::start_with(name, WIDGETS, toml, sky, first, |_| {})
}

#[test]
#[ignore]
fn pictures_of_the_weather_widget_and_its_painel_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    // one state alone, to look at it while it is being drawn
    let only = std::env::var("KOEMA_SCENE").ok();
    let mut scene = scene("fotos-clima", Some(LISBON), sky(1, true, 23.0, 14), None);
    ready(&mut scene);
    // one combination alone, as "escuro-plumagem-escura"
    let combo = std::env::var("KOEMA_COMBO").ok();
    for combination in COMBINATIONS.into_iter().filter(|(tema, _, plumagem, _)| {
        combo
            .as_deref()
            .is_none_or(|only| only == format!("{tema}-{plumagem}"))
    }) {
        look(&mut scene, combination, "");
        // back to the first city and the units of the system, and the first forecast
        std::fs::write(scene.runtime_dir.join("config/koema/weather.toml"), LISBON).unwrap();
        scene.a_while(Duration::from_millis(600));
        for state in WITH_A_FORECAST.iter().filter(|state| {
            only.as_deref()
                .is_none_or(|only| only.split(',').any(|name| name == state.name))
        }) {
            picture_state(&mut scene, &mut camera, state, combination);
        }
    }
}

/// A city that is not the one in force, each time: a request goes out for it and the slow answer
/// is awaited from now (the client gives up after 20 s, so the state would otherwise be a failure
/// by the time the third picture is taken).
fn waiting_for_another_city(scene: &mut Scene) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PORTO: AtomicBool = AtomicBool::new(false);
    let file = match PORTO.fetch_xor(true, Ordering::SeqCst) {
        false => LISBON
            .replace("38.72509", "41.14961")
            .replace("-9.1498", "-8.61099"),
        true => LISBON.to_owned(),
    };
    std::fs::write(scene.runtime_dir.join("config/koema/weather.toml"), file).unwrap();
    scene.until("the wait", |seen| {
        painel(seen).says("Buscando o clima…").then_some(())
    });
    scene.a_while(Duration::from_millis(300));
}

/// No city; the forecast on its way; no connection; the service down; the service saying to wait;
/// a forecast that is old. Each is a Shell of its own, since each starts from nothing.
#[test]
#[ignore]
fn pictures_of_the_weather_without_a_forecast() {
    let Some(mut camera) = Camera::new() else { return };
    type Start = fn() -> Scene;
    type Apply = fn(&mut Scene);
    let starts: [(&str, Start, Apply); 6] = [
        (
            "sem-cidade",
            || scene("fotos-clima-sem-cidade", None, Sky::default(), None),
            |_| {},
        ),
        (
            "carregando",
            || {
                let slow = Reply::Slow(Duration::from_secs(900), "{}".to_owned());
                scene("fotos-clima-carregando", Some(LISBON), Sky::default(), Some(slow))
            },
            waiting_for_another_city,
        ),
        (
            "sem-rede",
            || {
                Scene::start_with(
                    "fotos-clima-sem-rede",
                    WIDGETS,
                    Some(LISBON),
                    Sky::default(),
                    None,
                    |runtime| std::fs::write(runtime.join("weather-server"), "http://127.0.0.1:9").unwrap(),
                )
            },
            |_| {},
        ),
        (
            "servico-fora-do-ar",
            || {
                scene(
                    "fotos-clima-fora-do-ar",
                    Some(LISBON),
                    Sky::default(),
                    Some(Reply::Status(500, None)),
                )
            },
            |_| {},
        ),
        (
            "limite-de-consultas",
            || {
                scene(
                    "fotos-clima-limite",
                    Some(LISBON),
                    Sky::default(),
                    Some(Reply::Status(429, None)),
                )
            },
            |_| {},
        ),
        (
            "dado-velho",
            || {
                let mut scene = scene(
                    "fotos-clima-velho",
                    Some(LISBON),
                    Sky::default().at_local_hour(14),
                    None,
                );
                scene.until("the temperature", |seen| {
                    (text(seen).as_deref() == Some("23°")).then_some(())
                });
                *scene.answers.forecast.lock().unwrap() = Some(Reply::Status(500, None));
                scene.skew(3 * 3600 * 1000);
                scene.until("the old forecast", |seen| {
                    widget(seen)
                        .filter(|widget| seen.description(widget).contains("Atualizado há 3 h"))
                        .map(|_| ())
                });
                scene
            },
            |_| {},
        ),
    ];
    let only = std::env::var("KOEMA_SCENE").ok();
    for (name, start, apply) in starts {
        if only
            .as_deref()
            .is_some_and(|only| !only.split(',').any(|wanted| wanted == name))
        {
            continue;
        }
        let mut scene = start();
        ready(&mut scene);
        let state = Step {
            name,
            ilha: true,
            apply,
        };
        for combination in COMBINATIONS {
            look(&mut scene, combination, "");
            // the state is the Shell's own: give it a moment to show what the look changed
            scene.a_while(Duration::from_millis(300));
            picture_state(&mut scene, &mut camera, &state, combination);
        }
    }
}

/// The text 1.5 times larger and the high contrast, in both Temas over the Plumagem each is made
/// for: the Painel with a forecast, with the search, and with no city.
#[test]
#[ignore]
fn pictures_of_the_weather_with_larger_text_and_high_contrast() {
    let Some(mut camera) = Camera::new() else { return };
    let mut scene = scene("fotos-clima-extras", Some(LISBON), sky(1, true, 23.0, 14), None);
    ready(&mut scene);
    let wanted = ["ceu-limpo-noite", "busca-varias-cidades"];
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        for (extra, name) in [
            ("\n[accessibility]\ntext_scale = 1.5\n", "texto-grande"),
            ("\n[accessibility]\nhigh_contrast = true\n", "alto-contraste"),
        ] {
            look(&mut scene, combination, extra);
            std::fs::write(scene.runtime_dir.join("config/koema/weather.toml"), LISBON).unwrap();
            scene.a_while(Duration::from_millis(600));
            for state in WITH_A_FORECAST
                .iter()
                .filter(|state| wanted.contains(&state.name))
            {
                let named = Step {
                    name: Box::leak(format!("{}-{name}", state.name).into_boxed_str()),
                    ilha: true,
                    apply: state.apply,
                };
                picture_state(&mut scene, &mut camera, &named, combination);
            }
        }
    }
    // no city, at the larger text
    let mut scene = self::scene("fotos-clima-extras-sem-cidade", None, Sky::default(), None);
    ready(&mut scene);
    let none = Step {
        name: "sem-cidade-texto-grande",
        ilha: true,
        apply: |_| {},
    };
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        look(&mut scene, combination, "\n[accessibility]\ntext_scale = 1.5\n");
        scene.a_while(Duration::from_millis(300));
        picture_state(&mut scene, &mut camera, &none, combination);
    }
    // no connection, at the larger text: the reason is said whole
    let mut scene = Scene::start_with(
        "fotos-clima-extras-sem-rede",
        WIDGETS,
        Some(LISBON),
        Sky::default(),
        None,
        |runtime| std::fs::write(runtime.join("weather-server"), "http://127.0.0.1:9").unwrap(),
    );
    ready(&mut scene);
    let offline = Step {
        name: "sem-rede-texto-grande",
        ilha: true,
        apply: |_| {},
    };
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        look(&mut scene, combination, "\n[accessibility]\ntext_scale = 1.5\n");
        scene.a_while(Duration::from_millis(300));
        picture_state(&mut scene, &mut camera, &offline, combination);
    }
    // the ten cities, at the larger text: the list scrolls inside the Painel, and the Painel keeps
    // inside the monitor
    let mut scene = self::scene(
        "fotos-clima-extras-dez",
        Some(LISBON),
        sky(1, true, 23.0, 14),
        None,
    );
    ready(&mut scene);
    let ten = Step {
        name: "busca-dez-cidades-texto-grande",
        ilha: true,
        apply: search_with_ten_cities,
    };
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        look(&mut scene, combination, "\n[accessibility]\ntext_scale = 1.5\n");
        scene.a_while(Duration::from_millis(600));
        picture_state(&mut scene, &mut camera, &ten, combination);
    }
}
