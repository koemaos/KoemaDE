//! The Ilha from the keyboard, as pictures for a person to look at: the gesture, the ring on each
//! Widget as the keyboard walks along the Ilha, the Painel a Widget opens with the keyboard inside
//! it, the way back; in both built-in Temas over the light and the dark Plumagem, with the text 1.5
//! times larger and in alto contraste, on a monitor of 1280x800 and one of 1024x768. A film does
//! the whole way in order.
//!
//! The Ilha is written out as a file (the Widgets of the status of the factory's, as a person's
//! file would have them), so that the pictures do not change with what the factory's Ilha gets.
//! Each ring is measured too: what the keyboard's ring is drawn over is what the same pixels
//! show with the keyboard on the next Widget, and the WCAG contrast of the one against the other is
//! printed, as `CONTRAST`; each picture prints a line `PHOTO` with its name and where the bar, the
//! Widget with the ring and, with a Painel, the Painel are, for the crops.
//!
//! `KOEMA_MONITOR` keeps only the monitor that wide, `KOEMA_SCENE` only the scenes it names
//! (comma between). The pictures are `ilha-teclado-<width>-<scene>-<step>-<tema>-<plumagem>.png`
//! and the film's frames `filme-ilha-teclado-<tema>-<ms>.png`.

use super::{
    ilha_sem_titulo::{HIGH_CONTRAST, LARGER_TEXT, LOOKS, dress},
    *,
};
use crate::{
    factory_ilha::Factory,
    ilha_teclado::{GESTURE, KEY_ENTER, KEY_ESC, KEY_HOME, KEY_RIGHT, KEY_TAB, KEY_UP},
};

/// How much of the top of the monitor the film shows, in px: the Ilha and the Painel it opens.
const FILM_HEIGHT: i32 = 480;

/// A box on the monitor: left, top, right and bottom.
type Area = (i32, i32, i32, i32);

const MONITORS: [(i32, i32); 2] = [(1280, 800), (1024, 768)];

/// The Widgets of the status of the factory's Ilha, written out.
const ISLAND: &str = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\n\
    right = [\"network\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\"]\n";

/// The scenes: what the person's accessibility settings are.
const SCENES: [(&str, &str); 3] = [
    ("repouso", ""),
    ("texto-grande", LARGER_TEXT),
    ("alto-contraste", HIGH_CONTRAST),
];

/// WCAG's relative luminance of an sRGB colour.
fn luminance([r, g, b]: [u8; 3]) -> f64 {
    let linear = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG's contrast ratio between two colours.
fn ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The ring of the box `area` (left, top, right, bottom, on the monitor) of `with` against what
/// `without` shows in the same pixels: how many pixels the ring changed, and the median, the
/// 10th percentile and the least of the contrast of each of them against what it covers.
fn ring_against_what_it_covers(
    with: &[u8],
    without: &[u8],
    width: i32,
    (left, top, right, bottom): (i32, i32, i32, i32),
) -> Option<(usize, f64, f64, f64)> {
    let mut ratios = Vec::new();
    for y in (top - 1).max(0)..bottom + 1 {
        for x in (left - 1).max(0)..right + 1 {
            let i = ((y * width + x) * 4) as usize;
            let pixel = |frame: &[u8]| [frame[i], frame[i + 1], frame[i + 2]];
            let (on, off) = (pixel(with), pixel(without));
            let changed: i32 = on
                .iter()
                .zip(off)
                .map(|(a, b)| (i32::from(*a) - i32::from(b)).abs())
                .sum();
            if changed > 60 {
                ratios.push(ratio(on, off));
            }
        }
    }
    if ratios.is_empty() {
        return None;
    }
    ratios.sort_by(f64::total_cmp);
    let at = |share: f64| ratios[((ratios.len() - 1) as f64 * share) as usize];
    Some((ratios.len(), at(0.5), at(0.1), ratios[0]))
}

/// What the keyboard is on in the bar `main`: the node and where it is on the monitor.
fn with_the_keyboard(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
) -> Option<(seen::Node, Area, Rectangle<i32, Logical>)> {
    let screen = koema_comp.read_the_ilha(shell, seen);
    let ilha = island_window(&screen, "main", "headless-1");
    let node = ilha.nodes().iter().find(|node| node.focused)?.clone();
    let bar = koema_comp.islands(shell, 1)?[0][0].geometry;
    let (x, y, width, height) = seen.extents(&node);
    let at = (
        bar.loc.x + x,
        bar.loc.y + y,
        bar.loc.x + x + width,
        bar.loc.y + y + height,
    );
    Some((node, at, bar))
}

/// The step of the walk a stop is photographed as, if it is.
fn step_of(name: &str, first: bool, last: bool, wide: bool) -> Option<&'static str> {
    let named = match name {
        _ if first => Some("primeiro"),
        "button Volume" => Some("volume"),
        _ if last => Some("ultimo"),
        "button Bateria" => Some("bateria"),
        _ if name.starts_with("button Tiling") => Some("tiling"),
        _ if name.contains("Águas") => Some("midia"),
        _ => None,
    };
    // the monitor and the scene that get every step; the others, the ends and the volume
    named.filter(|step| wide || ["primeiro", "volume", "ultimo"].contains(step))
}

#[test]
#[ignore]
fn pictures_of_the_ilha_from_the_keyboard_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let scenes = std::env::var("KOEMA_SCENE").ok();
    let only: Option<i32> = std::env::var("KOEMA_MONITOR")
        .ok()
        .and_then(|width| width.parse().ok());
    for size in MONITORS
        .into_iter()
        .filter(|size| only.is_none_or(|only| only == size.0))
    {
        let mut factory =
            Factory::start_with(&format!("fotos-ilha-teclado-{}", size.0), size, Some(ISLAND), 2);
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the wallpaper", |k, s| {
                k.wallpapers_over(s, &[size])
            });
        factory.notices_for(3, 400);
        factory.state(true, true);
        let mut app = TestWindow::open(
            &mut factory.koema_comp,
            &mut factory.shell,
            "org.koemaos.TestApp",
            "Relatório trimestral",
        );
        let window = factory.koema_comp.state.space.elements().next().unwrap().clone();
        factory
            .koema_comp
            .state
            .space
            .map_element(window, (size.0 / 3, 260), false);
        app.sync(&mut factory.koema_comp, &mut factory.shell);
        let output = factory.koema_comp.outputs[0].clone();
        let config = factory.config.clone();
        for (scene, accessibility) in SCENES {
            if scenes
                .as_deref()
                .is_some_and(|scenes| !scenes.split(',').any(|name| name == scene))
            {
                continue;
            }
            for (tema, scheme, background, image) in LOOKS {
                let Factory {
                    koema_comp,
                    shell,
                    seen,
                    ..
                } = &mut factory;
                dress(koema_comp, shell, &config, (scheme, image), accessibility);
                koema_comp.idle(shell);

                let wide = size.0 == 1280 && scene == "repouso";
                let picture =
                    |step: &str| format!("ilha-teclado-{}-{scene}-{step}-{tema}-{background}", size.0);
                // the gesture, and the walk along the Ilha to its end, a frame at each stop
                koema_comp.chord(GESTURE);
                koema_comp.run_until(shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
                let mut stops: Vec<(String, Area, Vec<u8>)> = Vec::new();
                let mut screen = camera::Screen::new(&output);
                let mut volume_at = 0;
                loop {
                    koema_comp.until_the_ilha_shows(shell, seen, "a Widget has the keyboard", |_, screen| {
                        let ilha = island_window(screen, "main", "headless-1");
                        ilha.nodes().iter().any(|node| node.focused).then_some(())
                    });
                    koema_comp.pause(shell, 600);
                    let Some((node, at, _)) = with_the_keyboard(koema_comp, shell, seen) else {
                        continue;
                    };
                    let name = format!("{} {}", node.role, node.name);
                    if stops.last().is_some_and(|(last, ..)| *last == name) {
                        break;
                    }
                    let frame = screen.frame(&mut koema_comp.state, true);
                    if name == "button Volume" {
                        volume_at = stops.len();
                    }
                    stops.push((name.clone(), at, frame));
                    koema_comp.type_key(KEY_RIGHT);
                    // the last has the ring still: the next reading tells it
                    koema_comp.pause(shell, 600);
                }
                // the contrast of each ring against what it covers, and the pictures
                let width = size.0;
                for (n, (name, at, frame)) in stops.iter().enumerate() {
                    let other = if n + 1 < stops.len() {
                        n + 1
                    } else {
                        n.saturating_sub(1)
                    };
                    let measured = ring_against_what_it_covers(frame, &stops[other].2, width, *at);
                    eprintln!(
                        "CONTRAST {} {n} {name:?} box={at:?}: {}",
                        picture("anel"),
                        measured.map_or("no ring found".to_owned(), |(pixels, median, tenth, least)| format!(
                            "{pixels} px, median {median:.2}, 10th percentile {tenth:.2}, least {least:.2}"
                        ))
                    );
                }
                // the pictures, by walking back to the stops they are of
                koema_comp.type_key(KEY_HOME);
                koema_comp.pause(shell, 600);
                let bar = koema_comp.islands(shell, 1).unwrap()[0][0].geometry;
                for (n, (name, at, _)) in stops.iter().enumerate() {
                    if n > 0 {
                        koema_comp.type_key(KEY_RIGHT);
                    }
                    let Some(step) = step_of(name, n == 0, n + 1 == stops.len(), wide) else {
                        continue;
                    };
                    let name = picture(step);
                    // the ring has to be there when the picture is taken
                    koema_comp.until_the_ilha_shows(shell, seen, "the keyboard on the stop", |_, screen| {
                        let ilha = island_window(screen, "main", "headless-1");
                        ilha.nodes().iter().any(|node| node.focused).then_some(())
                    });
                    koema_comp.pause(shell, 600);
                    camera.take(&mut koema_comp.state, &output, &name);
                    eprintln!(
                        "PHOTO {name} bar={},{},{},{} box={},{},{},{}",
                        bar.loc.x,
                        bar.loc.y,
                        bar.size.w,
                        bar.size.h,
                        at.0,
                        at.1,
                        at.2 - at.0,
                        at.3 - at.1
                    );
                }
                // the Painel of the volume, opened by Enter, with the keyboard inside it
                koema_comp.type_key(KEY_HOME);
                koema_comp.pause(shell, 600);
                for _ in 0..volume_at {
                    koema_comp.type_key(KEY_RIGHT);
                    koema_comp.pause(shell, 600);
                }
                koema_comp.type_key(KEY_ENTER);
                let panel = koema_comp.run_until(shell, "the Painel with the keyboard", |k, s| {
                    k.panel_with_the_keyboard(s)
                });
                koema_comp.pause(shell, 600);
                koema_comp.type_key(KEY_TAB);
                koema_comp.pause(shell, 600);
                koema_comp.pause(shell, 600);
                let name = picture("painel");
                camera.take(&mut koema_comp.state, &output, &name);
                eprintln!(
                    "PHOTO {name} bar={},{},{},{} panel={},{},{},{}",
                    bar.loc.x,
                    bar.loc.y,
                    bar.size.w,
                    bar.size.h,
                    panel.geometry.loc.x,
                    panel.geometry.loc.y,
                    panel.geometry.size.w,
                    panel.geometry.size.h
                );
                // Esc closes it and the ring is back on the Widget; Esc again, and the window has the keyboard
                koema_comp.type_key(KEY_ESC);
                koema_comp.run_until(shell, "back on the Widget", |k, s| {
                    k.panels(s)
                        .is_empty()
                        .then(|| k.island_with_the_keyboard(s))
                        .flatten()
                });
                koema_comp.pause(shell, 600);
                if wide {
                    camera.take(&mut koema_comp.state, &output, &picture("volta"));
                }
                koema_comp.type_key(KEY_ESC);
                koema_comp.run_until(shell, "the window has it", |k, s| {
                    k.island_with_the_keyboard(s).is_none().then_some(())
                });
            }
        }
        let _ = KEY_UP;
    }
}

/// The whole way as a film: the gesture, the walk along the Widgets, a turn of the volume from the
/// keyboard, Enter opening the Painel, a Tab inside it, Esc back to the Widget, Esc back to the
/// window. The frames are the monitor drawn one after the other as the clock runs (the real clock,
/// so how often depends on how fast this machine draws): `filme-ilha-teclado-<tema>-<ms>.png`,
/// `<ms>` the milliseconds from the first frame, five digits.
#[test]
#[ignore]
fn pictures_of_the_ilha_from_the_keyboard_as_a_film() {
    use crate::ilha_teclado::KEY_DOWN;
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let size = MONITORS[0];
    let mut factory = Factory::start_with("filme-ilha-teclado", size, Some(ISLAND), 2);
    factory
        .koema_comp
        .run_until(&mut factory.shell, "the wallpaper", |k, s| {
            k.wallpapers_over(s, &[size])
        });
    factory.notices_for(3, 400);
    factory.state(true, true);
    let mut app = TestWindow::open(
        &mut factory.koema_comp,
        &mut factory.shell,
        "org.koemaos.TestApp",
        "Relatório trimestral",
    );
    let window = factory.koema_comp.state.space.elements().next().unwrap().clone();
    factory
        .koema_comp
        .state
        .space
        .map_element(window, (size.0 / 3, 260), false);
    app.sync(&mut factory.koema_comp, &mut factory.shell);
    let output = factory.koema_comp.outputs[0].clone();
    let config = factory.config.clone();
    // the dark Tema over the dark Plumagem and the light over the light
    for look in [LOOKS[1], LOOKS[2]] {
        let (tema, scheme, _, image) = look;
        let Factory {
            koema_comp,
            shell,
            seen,
            ..
        } = &mut factory;
        dress(koema_comp, shell, &config, (scheme, image), "");
        koema_comp.idle(shell);
        let mut screen = camera::Screen::new(&output);
        screen.frame(&mut koema_comp.state, true);
        koema_comp.state.clock = animation::Clock::Monotonic;
        let began = Instant::now();
        // kept in memory and saved at the end: saving a frame costs more than drawing it
        let mut frames: Vec<(u128, Vec<u8>)> = Vec::new();
        let mut film = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                koema_comp.turn(shell);
                let frame = screen.frame(&mut koema_comp.state, false);
                // the top of the monitor, where the Ilha and its Painel are; a frame that is the
                // last one again is not kept (a film has the time of each frame)
                let top = frame[..(size.0 * FILM_HEIGHT * 4) as usize].to_vec();
                if frames.last().is_none_or(|(_, last)| *last != top) {
                    frames.push((began.elapsed().as_millis(), top));
                }
                thread::sleep(Duration::from_millis(30));
            }
        };
        film(koema_comp, shell, 500);
        koema_comp.chord(GESTURE);
        film(koema_comp, shell, 1000);
        // Right to the Volume, a moment on each Widget
        let mut on = String::new();
        for _ in 0..16 {
            let node = with_the_keyboard(koema_comp, shell, seen)
                .map(|(node, ..)| format!("{} {}", node.role, node.name));
            on = node.unwrap_or_default();
            if on == "button Volume" {
                break;
            }
            koema_comp.type_key(KEY_RIGHT);
            film(koema_comp, shell, 450);
        }
        assert_eq!(on, "button Volume", "the walk reached the volume");
        // a turn down of the volume, from the keyboard
        koema_comp.type_key(KEY_DOWN);
        film(koema_comp, shell, 900);
        koema_comp.type_key(KEY_ENTER);
        koema_comp.run_until(shell, "the Painel with the keyboard", |k, s| {
            k.panel_with_the_keyboard(s)
        });
        film(koema_comp, shell, 1200);
        koema_comp.type_key(KEY_TAB);
        film(koema_comp, shell, 800);
        koema_comp.type_key(KEY_TAB);
        film(koema_comp, shell, 700);
        koema_comp.type_key(KEY_ESC);
        film(koema_comp, shell, 1200);
        koema_comp.type_key(KEY_ESC);
        film(koema_comp, shell, 1000);
        eprintln!(
            "filme-ilha-teclado-{tema}: {} frames in {} ms",
            frames.len(),
            began.elapsed().as_millis()
        );
        for (at, frame) in &frames {
            camera::save(
                &folder.join(format!("filme-ilha-teclado-{tema}-{at:05}.png")),
                (size.0, FILM_HEIGHT),
                frame,
            );
        }
        koema_comp.state.clock = animation::Clock::Off;
        // the volume back where it was, and the keyboard with the window, for the next look
        koema_comp.run_until(shell, "the window has the keyboard", |k, s| {
            k.island_with_the_keyboard(s).is_none().then_some(())
        });
    }
}
