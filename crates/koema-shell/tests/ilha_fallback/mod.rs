//! The Ilha under a Tema of the user's that knows only the Barra de Tarefas: the Widgets keep the
//! look Koema Escuro gives them, the ones with a drawing of their own too. Judged on the pixels the
//! compositor draws, since a rule that is missing leaves a Widget there and empty.

use super::*;
use crate::tiling_widget::{BTN_MIDDLE, middle_of, on_the_ilha};

const SIZE: (i32, i32) = (1280, 720);

/// How many pixels of `part` of `frame` (RGBA) are not the colour most of `part` has: what a
/// Widget draws over the Ilha's background.
fn drawn_in(frame: &[u8], part: Rectangle<i32, Logical>) -> usize {
    let pixels: Vec<[u8; 4]> = crop(frame, SIZE.0, part)
        .chunks(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    let mut counts = std::collections::HashMap::new();
    for pixel in &pixels {
        *counts.entry(*pixel).or_insert(0usize) += 1;
    }
    let background = counts.into_iter().max_by_key(|(_, n)| *n).unwrap().0;
    let far = |a: u8, b: u8| a.abs_diff(b) > 40;
    pixels
        .iter()
        .filter(|p| (0..3).any(|i| far(p[i], background[i])))
        .count()
}

/// Each Widget of the Ilha named in `widgets`, as the accessibility tree names its button, drawn
/// under the Tema `tema` says (`None`: Koema Escuro): the pixels of each that are not the Ilha's
/// background.
fn drawn_under(name: &str, tema: Option<&str>, widgets: &[&str]) -> Vec<usize> {
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"tiling\", \"calendar\", \"timer\", \"weather\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    if let Some(css) = tema {
        std::fs::create_dir_all(config.join("themes")).unwrap();
        std::fs::write(config.join("themes/mine.css"), css).unwrap();
        std::fs::write(config.join("shell.toml"), "theme = \"mine.css\"\n").unwrap();
    }
    let seen = Seen::start(&format!("shell-{name}"));
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the Tiling on, so that its icon is the windows of a layout and not the outline of one
    let off = koema_comp.until_screen(&mut shell, &seen, "the Tiling Widget", |_, screen| {
        on_the_ilha(screen, "Tiling desligado")
    });
    let at = middle_of(&mut koema_comp, &mut shell, &seen, &off);
    koema_comp.press_and_release_button(at, BTN_MIDDLE);
    koema_comp.until_screen(&mut shell, &seen, "the Tiling on", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: BSP")
    });
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koema_comp.idle(&mut shell);
    let bar = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1))[0][0].geometry;
    let screen = koema_comp.read_screen(&mut shell, &seen);
    let mut frames = camera::Screen::new(&output);
    let frame = frames.frame(&mut koema_comp.state, true);
    widgets
        .iter()
        .map(|widget| {
            let ilha = island_window(&screen, "main", "headless-1");
            let nodes = ilha.nodes();
            let button = (nodes.iter())
                .find(|node| node.role == "button" && node.name.starts_with(widget))
                .unwrap_or_else(|| panic!("{widget} is on the Ilha: {}", screen.dump()));
            let (x, y, width, height) = seen.extents(button);
            drawn_in(
                &frame,
                Rectangle::new((bar.loc.x + x, bar.loc.y + y).into(), (width, height).into()),
            )
        })
        .collect()
}

/// A Tema that styles the Barra de Tarefas and nothing else: the Ilha is drawn by what the shell
/// gives every Tema, and its Widgets show what they have to show.
#[test]
fn under_a_tema_that_knows_only_the_taskbar_the_ilhas_widgets_draw_what_they_show() {
    let widgets = ["Tiling", "Calendário", "Timer", "Clima"];
    let escuro = drawn_under("ilha-fallback-escuro", None, &widgets);
    let mine = drawn_under(
        "ilha-fallback-mine",
        Some(".taskbar { min-height: 40px; }\n"),
        &widgets,
    );
    for (widget, (escuro, mine)) in widgets.iter().zip(escuro.iter().zip(&mine)) {
        assert!(
            *escuro > 20,
            "{widget} draws something in Koema Escuro ({escuro})"
        );
        assert!(
            *mine > 20,
            "{widget} draws something under the user's Tema ({mine}; Koema Escuro: {escuro})"
        );
    }
}
