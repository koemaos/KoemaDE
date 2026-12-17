//! The Ilha on monitors of 1280 and of 1024 px, with the Widgets that widen it most: the factory's
//! left Zona and a right one with a player, the processor and memory, the network speed, the
//! volume, the layout of the keyboard, the calendar and the timer. Pictures of what a bar does
//! when its Widgets are wider than the monitor; each scene prints how wide the bar is.
//!
//! Pictures are `<scene>-<tema>[-alto-contraste].png`; `<scene>-<tema>-rolado.png` is the bar
//! after the wheel took it to its end.

use super::*;
use crate::{
    camera::Camera,
    ilha_larga::{FOUR_MORE, World},
};

/// A scene: its name, the monitor, the text's size and the Widgets of the right Zona.
const SCENES: [(&str, (i32, i32), &str, &str); 5] = [
    ("1280-texto-grande", (1280, 720), "1.5", FOUR_MORE),
    ("1024", (1024, 768), "1.0", FOUR_MORE),
    ("1024-texto-grande-quatro", (1024, 768), "1.5", FOUR_MORE),
    (
        "1024-texto-grande-uso",
        (1024, 768),
        "1.5",
        "\"media\", \"cpu_memory\", \"network_speed\", \"volume\", \"keyboard_layout\"",
    ),
    // not a Widget the Ilha has for this: the button of the Ajustes rápidos stands where a
    // "more" button would go, after the Widgets that still fit
    (
        "1024-texto-grande-mais",
        (1024, 768),
        "1.5",
        "\"media\", \"cpu_memory\", \"network_speed\", \"volume\", \"keyboard_layout\", \"quick_settings\"",
    ),
];

/// The Tema's name, its `color_scheme`, the Plumagem it is looked at over, and what is added to
/// the text's size in `appearance.toml`.
const LOOKS: [(&str, &str, &str, &str); 3] = [
    ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png", ""),
    ("claro", "light", "koema-plumagem-claro-3840x2160.png", ""),
    (
        "escuro-alto-contraste",
        "dark",
        "koema-plumagem-escuro-3840x2160.png",
        "high_contrast = true\n",
    ),
];

#[test]
#[ignore]
fn pictures_of_the_ilha_on_monitors_narrower_than_its_widgets() {
    use smithay::{
        backend::input::{Axis, AxisSource},
        input::pointer::AxisFrame,
    };
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    for (scene, monitor, text_scale, right) in SCENES {
        let mut world = World::start(&format!("fotos-ilha-cabe-{scene}"), monitor, text_scale, right);
        for (tema, scheme, image, extra) in LOOKS {
            // alto contraste only where the bar is widest
            if !extra.is_empty() && scene != "1280-texto-grande" {
                continue;
            }
            choose_scheme(&world.config, scheme);
            std::fs::write(
                world.config.join("appearance.toml"),
                format!(
                    "[wallpaper]\nimage = \"{}\"\n[accessibility]\ntext_scale = {text_scale}\n{extra}",
                    wallpapers.join(image).display()
                ),
            )
            .unwrap();
            world.koema_comp.state.load_config(&world.config);
            let measured = world.measure();
            let picture = format!("{scene}-{tema}");
            world
                .koema_comp
                .picture(&mut world.shell, &mut camera, &picture, |_, _| true);
            eprintln!(
                "{picture}: the Ilha is {} px wide, from x={}; cut: {:?}",
                measured.bar.size.w,
                measured.bar.loc.x,
                measured.cut()
            );
            // the bar that does not fit: after the wheel took it to its end
            if !measured.cut().is_empty() && tema == "escuro" {
                let over = (
                    f64::from(measured.bar.loc.x + 200),
                    f64::from(measured.bar.loc.y + measured.bar.size.h / 2),
                );
                let deadline = Instant::now() + TIMEOUT;
                loop {
                    let time = world.koema_comp.time();
                    world.koema_comp.state.pointer_motion(over.into(), time);
                    let frame = AxisFrame::new(time)
                        .source(AxisSource::Wheel)
                        .value(Axis::Vertical, 150.0)
                        .v120(Axis::Vertical, 1200);
                    world.koema_comp.state.pointer_axis(frame);
                    if !world.measure().cut().contains(&"Timer") {
                        break;
                    }
                    assert!(Instant::now() < deadline, "the wheel brought the last Widget");
                }
                let picture = format!("{scene}-{tema}-rolado");
                world
                    .koema_comp
                    .picture(&mut world.shell, &mut camera, &picture, |_, _| true);
            }
        }
    }
}

/// The title of a window of 120 letters, which a `window_title` Widget of `max_length = 200` shows
/// whole in the label and cuts to the room it keeps.
const LONG_TITLE: &str = "Relatório de testes da Ilha com um título de janela muito comprido, escrito só para \
                          ver quanto espaço o Widget do título reserva";

/// The Ilha on a monitor of 1280 px whose title Widget asks for 200 letters, with a window of a
/// long title in front: how much room the title keeps, and whether the media and the volume after
/// it are in view. Pictures are `titulo-200-<tema>.png`.
#[test]
#[ignore]
fn pictures_of_the_ilha_whose_title_asks_for_two_hundred_letters() {
    let Some(mut camera) = Camera::new() else { return };
    let toml = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"long\"]\n\
                right = [\"media\", \"volume\"]\n\n[widget.long]\ntype = \"window_title\"\nmax_length = 200\n";
    let mut world = World::start_with("fotos-ilha-titulo-200", (1280, 720), "1.0", toml);
    let _window = TestWindow::open(
        &mut world.koema_comp,
        &mut world.shell,
        "org.koemaos.TestApp",
        LONG_TITLE,
    );
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    for (tema, scheme, image, _) in &LOOKS[..2] {
        choose_scheme(&world.config, scheme);
        std::fs::write(
            world.config.join("appearance.toml"),
            format!(
                "[wallpaper]\nimage = \"{}\"\n[accessibility]\ntext_scale = 1.0\n",
                wallpapers.join(image).display()
            ),
        )
        .unwrap();
        world.koema_comp.state.load_config(&world.config);
        let seen = &world.seen;
        world
            .koema_comp
            .run_until(&mut world.shell, "the long title on the Ilha", |_, _| {
                let ilha = island_window(&seen.screen(), "main", "headless-1");
                ilha.find("label", LONG_TITLE)?;
                ilha.find("button", "Volume").map(drop)
            });
        let measured = world.measure();
        let picture = format!("titulo-200-{tema}");
        world
            .koema_comp
            .picture(&mut world.shell, &mut camera, &picture, |_, _| true);
        eprintln!(
            "{picture}: the Ilha is {} px wide, from x={}; cut: {:?}",
            measured.bar.size.w,
            measured.bar.loc.x,
            measured.cut()
        );
    }
}
