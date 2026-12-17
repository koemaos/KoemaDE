//! The timer Widget of the Ilha and its Painel, in both built-in Temas over the light and the dark
//! Plumagem: the Widget with nothing going, counting, paused, in the last hour and the last
//! seconds, ended, and as a Pomodoro in a focus and in a break; the Painel on each tab and in
//! each state, with the times of the Pomodoro open; the keyboard on a button, the text 1.5 times
//! larger, the high contrast and the Aviso that tells of the end. The clock the timer counts on is
//! moved by the test, so nothing waits for a minute to go by.
//!
//! Each state is two pictures: `timer-<state>-painel-<tema>-<plumagem>` with the Painel open, and
//! `timer-<state>-ilha-<tema>-<plumagem>` with it closed, the Ilha as it is when a person is not
//! looking at the Painel.

use super::*;
use crate::{
    camera::Camera,
    timer_widget::{Scene, painel, time, widget},
};

const KEY_1: u32 = 2;
const KEY_TAB: u32 = 15;
const KEY_ESC: u32 = 1;
const KEY_LEFTCTRL: u32 = 29;
const KEY_A: u32 = 30;

fn digit(number: u32) -> u32 {
    // evdev's 1 to 9 are 2 to 10 and 0 is 11
    match number {
        0 => 11,
        n => KEY_1 + n - 1,
    }
}

/// Which pictures a state has.
#[derive(Clone, Copy, PartialEq)]
enum Shots {
    /// The Painel open, and then the Ilha with it closed.
    Both,
    /// The Painel open.
    Painel,
    /// The Ilha with the Painel closed, the Shell got there on its own: a state that does not
    /// last, as the last seconds do not, is pictured once for each.
    Ilha,
}

/// What a state is, and how a person gets the Shell there from nothing started with the Painel
/// open on the Timer tab.
struct Condition {
    name: &'static str,
    shots: Shots,
    get_there: fn(&mut Scene),
}

/// The clock moved so that what began `started` ago, with `then` the clock's skew when it began,
/// has `total` seconds in all and `left` of them left, and the Widget shows it.
fn left(scene: &mut Scene, (started, then): (Instant, u64), total: u64, left: u64) {
    let real = started.elapsed().as_millis() as u64;
    // a second more than asked for: reading the tree is slow, and the picture follows a moment
    // after the clock moves, in which the time goes down by that much; nothing waits for the
    // exact text
    scene.skew(
        (then + (total - left) * 1000)
            .saturating_sub(real)
            .saturating_sub(1000),
    );
    scene.a_while(Duration::from_millis(500));
}

fn begin(scene: &mut Scene) -> (Instant, u64) {
    scene.press("Iniciar");
    (Instant::now(), scene.skewed)
}

fn timer_counting(scene: &mut Scene) {
    scene.press("15 minutos");
    let from = begin(scene);
    left(scene, from, 900, 12 * 60 + 34);
}

fn timer_paused(scene: &mut Scene) {
    timer_counting(scene);
    scene.press("Pausar");
}

/// The minutes and seconds typed in the fields, as a person does.
fn typed(scene: &mut Scene, minutes: u32, seconds: u32) {
    for (field, value) in [("Minutos", minutes), ("Segundos", seconds)] {
        scene.focus("spin button", field);
        scene.koema_comp.chord(&[KEY_LEFTCTRL, KEY_A]);
        for place in [value / 10, value % 10] {
            scene.type_key(digit(place));
        }
        scene.type_key(KEY_TAB);
    }
}

fn timer_an_hour(scene: &mut Scene) {
    typed(scene, 62, 3);
    scene.until("1:02:03 in the field", |seen| {
        let minutes = painel(seen).find("spin button", "Minutos").cloned()?;
        (seen.value(&minutes) == 62.0).then_some(())
    });
    scene.press("Iniciar");
    scene.until("the hour", |seen| {
        time(seen).filter(|shown| shown.starts_with("1:02:0"))
    });
}

/// The last seconds are ten, and a picture follows the clock by a few, more when the machine is
/// busy: eleven are left when the clock is moved, and the picture is of the sixth or so.
fn timer_last_seconds(scene: &mut Scene) {
    scene.press("1 minuto");
    let from = begin(scene);
    left(scene, from, 60, 12);
}

fn timer_ended(scene: &mut Scene) {
    scene.press("1 minuto");
    let from = begin(scene);
    scene.skew(from.1 + 61_000);
    scene.until("the end", |seen| time(seen).filter(|shown| shown == "00:00"));
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Aviso", |k, _| k.avisos_when(1));
}

fn stopwatch_counting(scene: &mut Scene) {
    scene.tab("Cronômetro");
    let from = begin(scene);
    scene.skew(from.1 + 135_000);
    scene.until("two minutes and a bit", |seen| {
        time(seen).filter(|shown| shown.starts_with("02:1"))
    });
}

fn stopwatch_paused(scene: &mut Scene) {
    stopwatch_counting(scene);
    scene.press("Pausar");
}

fn pomodoro_counting(scene: &mut Scene) {
    scene.tab("Pomodoro");
    let from = begin(scene);
    left(scene, from, 25 * 60, 21 * 60 + 7);
}

fn pomodoro_paused(scene: &mut Scene) {
    pomodoro_counting(scene);
    scene.press("Pausar");
}

fn pomodoro_break(scene: &mut Scene) {
    scene.tab("Pomodoro");
    let from = begin(scene);
    // the focus ended, the break began, and 3:20 of it is left
    left(scene, from, 25 * 60 + 5 * 60, 3 * 60 + 20);
    scene.until("the break", |seen| painel(seen).says("Pausa curta").then_some(()));
}

fn pomodoro_adjust(scene: &mut Scene) {
    scene.tab("Pomodoro");
    scene.press("Ajustar tempos");
    scene.until("the times", |seen| {
        painel(seen).find("spin button", "Foco").map(|_| ())
    });
}

fn timer_keyboard(scene: &mut Scene) {
    scene.focus("button", "Iniciar");
}

/// The shortcut that is also the one chosen: the ring over the box that says it is.
fn timer_keyboard_on_a_shortcut(scene: &mut Scene) {
    scene.focus("button", "5 minutos");
}

fn timer_keyboard_on_a_field(scene: &mut Scene) {
    scene.focus("spin button", "Segundos");
}

/// Every state, in the order they are pictured. Each starts with nothing going.
const STATES: [Condition; 18] = [
    Condition {
        name: "timer-parado",
        shots: Shots::Both,
        get_there: |_| {},
    },
    Condition {
        name: "timer-contando",
        shots: Shots::Both,
        get_there: timer_counting,
    },
    Condition {
        name: "timer-pausado",
        shots: Shots::Both,
        get_there: timer_paused,
    },
    Condition {
        name: "timer-uma-hora",
        shots: Shots::Both,
        get_there: timer_an_hour,
    },
    Condition {
        name: "timer-ultimos-segundos",
        shots: Shots::Painel,
        get_there: timer_last_seconds,
    },
    Condition {
        name: "timer-ultimos-segundos",
        shots: Shots::Ilha,
        get_there: timer_last_seconds,
    },
    Condition {
        name: "timer-terminado",
        shots: Shots::Both,
        get_there: timer_ended,
    },
    Condition {
        name: "timer-teclado",
        shots: Shots::Painel,
        get_there: timer_keyboard,
    },
    Condition {
        name: "timer-teclado-atalho",
        shots: Shots::Painel,
        get_there: timer_keyboard_on_a_shortcut,
    },
    Condition {
        name: "timer-teclado-campo",
        shots: Shots::Painel,
        get_there: timer_keyboard_on_a_field,
    },
    Condition {
        name: "cronometro-parado",
        shots: Shots::Both,
        get_there: |scene| scene.tab("Cronômetro"),
    },
    Condition {
        name: "cronometro-contando",
        shots: Shots::Both,
        get_there: stopwatch_counting,
    },
    Condition {
        name: "cronometro-pausado",
        shots: Shots::Both,
        get_there: stopwatch_paused,
    },
    Condition {
        name: "pomodoro-parado",
        shots: Shots::Both,
        get_there: |scene| scene.tab("Pomodoro"),
    },
    Condition {
        name: "pomodoro-foco",
        shots: Shots::Both,
        get_there: pomodoro_counting,
    },
    Condition {
        name: "pomodoro-pausado",
        shots: Shots::Both,
        get_there: pomodoro_paused,
    },
    Condition {
        name: "pomodoro-pausa",
        shots: Shots::Both,
        get_there: pomodoro_break,
    },
    Condition {
        name: "pomodoro-ajustar",
        shots: Shots::Painel,
        get_there: pomodoro_adjust,
    },
];

/// Back to nothing going, the Painel closed, on the Timer tab with its usual five minutes.
fn clear(scene: &mut Scene) {
    scene.koema_comp.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "no Painel", |k, s| k.no_panel(s, None));
    scene.open();
    for tab in ["Pomodoro", "Cronômetro", "Timer"] {
        scene.tab(tab);
        let reset = painel(&scene.seen).find("button", "Zerar").cloned();
        if reset.is_some_and(|button| button.sensitive) {
            scene.press("Zerar");
        }
    }
    scene.press("5 minutos");
    scene.koema_comp.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "no Painel", |k, s| k.no_panel(s, None));
    // the Avisos of the state before are gone before the next one is pictured
    scene
        .koema_comp
        .run_until(&mut scene.shell, "no Aviso", |k, _| k.avisos_when(0));
}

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

/// A picture of the whole monitor, named for the state and the combination.
fn shoot(
    scene: &mut Scene,
    camera: &mut Camera,
    (state, what): (&str, &str),
    (tema, _, plumagem, _): (&str, &str, &str, &str),
    painel_open: bool,
) {
    let name = format!("{state}-{what}-{tema}-{plumagem}");
    scene
        .koema_comp
        .picture(&mut scene.shell, camera, &name, |k, s| match painel_open {
            true => k.panel_with_the_keyboard(s).is_some(),
            false => k.no_panel(s, None).is_some(),
        });
}

/// Drives the Shell to `state` and pictures it with the Painel open, and then with it closed.
fn picture_state(
    scene: &mut Scene,
    camera: &mut Camera,
    state: &Condition,
    combination: (&str, &str, &str, &str),
) {
    clear(scene);
    scene.open();
    (state.get_there)(scene);
    scene.koema_comp.idle(&mut scene.shell);
    if state.shots != Shots::Ilha {
        shoot(scene, camera, (state.name, "painel"), combination, true);
    }
    if state.shots != Shots::Painel {
        scene.koema_comp.type_key(KEY_ESC);
        scene
            .koema_comp
            .run_until(&mut scene.shell, "the Painel closed", |k, s| k.no_panel(s, None));
        scene.until("the Widget closed", |seen| widget(seen).filter(|w| !w.expanded));
        shoot(scene, camera, (state.name, "ilha"), combination, false);
    }
}

#[test]
#[ignore]
fn pictures_of_the_timer_widget_and_its_painel_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    // one state alone, to look at it while it is being drawn
    let only = std::env::var("KOEMA_SCENE").ok();
    let mut scene = Scene::start(
        "fotos-timer",
        "\"workspaces\", \"timer\", \"clock\", \"quick_settings\"",
    );
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
    // one combination alone, as "escuro-plumagem-escura"
    let combo = std::env::var("KOEMA_COMBO").ok();
    for combination in COMBINATIONS.into_iter().filter(|(tema, _, plumagem, _)| {
        combo
            .as_deref()
            .is_none_or(|only| only == format!("{tema}-{plumagem}"))
    }) {
        look(&mut scene, combination, "");
        for state in STATES.iter().filter(|state| {
            only.as_deref()
                .is_none_or(|only| only.split(',').any(|name| name == state.name))
        }) {
            picture_state(&mut scene, &mut camera, state, combination);
        }
    }
}

/// The text 1.5 times larger, the high contrast, and the Aviso that tells of an end, in both
/// Temas over the Plumagem each is made for: the Painel with a timer counting.
#[test]
#[ignore]
fn pictures_of_the_timer_with_larger_text_high_contrast_and_the_aviso_of_the_end() {
    let Some(mut camera) = Camera::new() else { return };
    let mut scene = Scene::start(
        "fotos-timer-extras",
        "\"workspaces\", \"timer\", \"clock\", \"quick_settings\"",
    );
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
    let state = |name| STATES.iter().find(|state| state.name == name).unwrap();
    let (counting, ended, adjust) = (
        state("timer-contando"),
        state("timer-terminado"),
        state("pomodoro-ajustar"),
    );
    for combination in [COMBINATIONS[0], COMBINATIONS[3]] {
        let (tema, ..) = combination;
        for (extra, name) in [
            ("\n[accessibility]\ntext_scale = 1.5\n", "texto-grande"),
            ("\n[accessibility]\nhigh_contrast = true\n", "alto-contraste"),
        ] {
            look(&mut scene, combination, extra);
            for state in [counting, adjust] {
                let named = Condition {
                    name: Box::leak(format!("{}-{name}", state.name).into_boxed_str()),
                    shots: state.shots,
                    get_there: state.get_there,
                };
                picture_state(&mut scene, &mut camera, &named, combination);
            }
        }
        look(&mut scene, combination, "");
        picture_state(&mut scene, &mut camera, ended, combination);
        let _ = tema;
    }
}
