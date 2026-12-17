//! The buttons of the title bar of the Painel de Configurações are drawn as the Moldura of Koema Comp
//! draws those of the other windows: three buttons of 46 x 32, and in each a square of 10 px at
//! 18, 11 with the lines the Moldura draws, 1 px thick (`koema-comp/src/frame.rs`, `draw_icon`); the
//! close one red under the pointer, its cross white. Judged on the pixels Koema Comp draws.

use super::*;

/// The side of the icon's square, its place in the button, and the size of a button.
const ICON: i32 = 10;
const AT: (i32, i32) = (18, 11);
const BUTTON: (i32, i32) = (46, 32);

/// The pixels of `rgba` (a monitor `width` wide) in `place`, as RGB rows.
fn region(rgba: &[u8], width: usize, place: (i32, i32)) -> Vec<Vec<[u8; 3]>> {
    (0..BUTTON.1)
        .map(|y| {
            (0..BUTTON.0)
                .map(|x| {
                    let at = ((place.1 + y) as usize * width + (place.0 + x) as usize) * 4;
                    [rgba[at], rgba[at + 1], rgba[at + 2]]
                })
                .collect()
        })
        .collect()
}

/// Where in `button` something is drawn over the colour of its corner: its pixels that differ
/// from it by more than 40 in some channel.
fn ink(button: &[Vec<[u8; 3]>]) -> Vec<(i32, i32)> {
    let background = button[1][1];
    let mut at = Vec::new();
    for (y, row) in button.iter().enumerate() {
        for (x, pixel) in row.iter().enumerate() {
            if (0..3).any(|c| pixel[c].abs_diff(background[c]) > 40) {
                at.push((x as i32, y as i32));
            }
        }
    }
    at
}

#[test]
fn the_title_bars_buttons_are_the_molduras_in_size_and_drawing() {
    let (mut koema_comp, mut painel, _config, seen) = open_seen("botoes-da-janela", |_| {});
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    let window = koema_comp.state.space.element_geometry(&window).unwrap();

    // the three buttons of the title bar: the last three buttons of the window's top, by place
    let nodes = seen.screen();
    let mut buttons: Vec<_> = nodes
        .all("button")
        .into_iter()
        .map(|node| (seen.extents(node), node))
        .filter(|((_, y, _, height), _)| *y < 40 && *height > 0)
        .collect();
    buttons.sort_by_key(|((x, ..), _)| *x);
    let [.., (minimize, _), (maximize, _), (close, _)] = buttons.as_slice() else {
        panic!("three buttons in the title bar: {buttons:?}");
    };
    for (name, (x, y, w, h)) in [("minimize", minimize), ("maximize", maximize), ("close", close)] {
        assert_eq!(
            (*w, *h),
            BUTTON,
            "{name} is as big as a button of the Moldura ({x}, {y})"
        );
    }
    assert_eq!(
        maximize.0 - minimize.0,
        BUTTON.0,
        "side by side, with nothing between them"
    );
    assert_eq!(close.0 - maximize.0, BUTTON.0);

    // the pointer on the close button: its red, 46 px wide, ending at the window's edge, the cross
    // white
    let row = window.loc.y + 16;
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(
        ((window.loc.x + window.size.w - 20) as f64, f64::from(row)).into(),
        time,
    );
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let rgba = screen.frame(&mut koema_comp.state, true);
    let is_red = |x: i32, row: i32| {
        let at = (row as usize * width + x as usize) * 4;
        rgba[at].abs_diff(196) < 6 && rgba[at + 1].abs_diff(43) < 6 && rgba[at + 2].abs_diff(28) < 6
    };
    let edge = window.loc.x + window.size.w;
    // in a row the icon and the rounded corner do not touch: the red is 46 wide and ends where the window does
    let top = window.loc.y + 10;
    let red = (window.loc.x..edge).filter(|&x| is_red(x, top)).count();
    assert!(
        is_red(edge - 1, top) && !is_red(edge - BUTTON.0 - 1, top) && red as i32 == BUTTON.0,
        "red from {} to {edge}, {red} wide",
        edge - BUTTON.0
    );
    let cross = {
        let at = ((window.loc.y + AT.1 + 5) as usize * width + (edge - BUTTON.0 + AT.0 + 5) as usize) * 4;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    };
    assert!(cross.iter().all(|&c| c > 200), "a white cross, not {cross:?}");

    // the pointer away: the three icons
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(
        ((window.loc.x + 300) as f64, (window.loc.y + 300) as f64).into(),
        time,
    );
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let rgba = screen.frame(&mut koema_comp.state, true);
    let place = |n: i32| (edge - n * BUTTON.0, window.loc.y);
    let inside = |(x, y): (i32, i32)| (0..ICON).contains(&(x - AT.0)) && (0..ICON).contains(&(y - AT.1));

    // minimise: a line, in the row the Moldura puts it, as long as the square is wide
    let drawn = ink(&region(&rgba, width, place(3)));
    assert!(
        drawn.len() >= 8 && drawn.iter().all(|&(x, y)| y == AT.1 + 4 && inside((x, AT.1))),
        "{drawn:?}"
    );
    // maximise: the outline of the square, nothing inside it
    let drawn = ink(&region(&rgba, width, place(2)));
    let outline = |&(x, y): &(i32, i32)| {
        inside((x, y)) && ([AT.0, AT.0 + ICON - 1].contains(&x) || [AT.1, AT.1 + ICON - 1].contains(&y))
    };
    assert!(drawn.len() >= 30 && drawn.iter().all(outline), "{drawn:?}");
    // close: the two diagonals of the square, and nothing else
    let drawn = ink(&region(&rgba, width, place(1)));
    assert!(drawn.iter().all(|p| inside(*p)), "{drawn:?}");
    assert!(
        (1..ICON - 1).all(|i| drawn.contains(&(AT.0 + i, AT.1 + i))),
        "{drawn:?}"
    );
    assert!(
        (1..ICON - 1).all(|i| drawn.contains(&(AT.0 + ICON - 1 - i, AT.1 + i))),
        "{drawn:?}"
    );

    // maximised, the middle button says restore: a square of 8 with the corner of another behind it
    let (alt, up) = (56, 103);
    koema_comp.chord(&mut painel, &[alt, up]);
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    let window = koema_comp.state.space.element_geometry(&window).unwrap();
    let rgba = screen.frame(&mut koema_comp.state, true);
    let edge = window.loc.x + window.size.w;
    let drawn = ink(&region(&rgba, width, (edge - 2 * BUTTON.0, window.loc.y)));
    let (x, y) = AT;
    let mut restore = Vec::new();
    for i in 0..8 {
        // the square: its four sides
        restore.extend([(x + i, y + 2), (x + i, y + 9), (x, y + 2 + i), (x + 7, y + 2 + i)]);
    }
    for i in 0..8 {
        // the corner behind it: up from the square's top, along the top, down the right side, and in
        restore.extend([(x + 2, y + i.min(2)), (x + 2 + i, y), (x + 9, y + i)]);
    }
    restore.extend([(x + 7, y + 7), (x + 8, y + 7), (x + 9, y + 7)]);
    let (mut drawn, mut expected) = (drawn, restore);
    drawn.sort();
    expected.sort();
    expected.dedup();
    assert_eq!(drawn, expected, "restore, as the Moldura draws it");
    assert_eq!(painel.ended, None);
}

/// The title of the Painel is at the left of its title bar, its first letter 12 to 16 px from the
/// window's edge, where the Moldura draws the title of the other windows (`koema-comp/src/frame.rs`,
/// `TITLE_PADDING` 12), and clear of the three buttons. Judged on the pixels Koema Comp draws.
#[test]
fn the_painels_title_is_at_the_left_of_the_title_bar_as_the_moldura_draws_it() {
    let (mut koema_comp, painel, _config, seen) = open_seen("titulo-a-esquerda", |_| {});
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    let window = koema_comp.state.space.element_geometry(&window).unwrap();
    let rgba = camera::Screen::new(&output).frame(&mut koema_comp.state, true);

    // the bar's colour, read where the title never is; the title's pixels are those that differ
    let pixel = |x: i32, y: i32| {
        let at = (y as usize * width + x as usize) * 4;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    };
    let background = pixel(window.loc.x + 300, window.loc.y + 16);
    let inked = |x: i32| {
        (window.loc.y + 6..window.loc.y + 26)
            .any(|y| (0..3).any(|c| pixel(x, y)[c].abs_diff(background[c]) > 40))
    };
    let first = (window.loc.x + 2..window.loc.x + 300).find(|&x| inked(x));
    assert!(
        first.is_some_and(|x| (12..=16).contains(&(x - window.loc.x))),
        "the title's first pixel is 12 to 16 px from the window's edge, not {:?}",
        first.map(|x| x - window.loc.x)
    );

    // and it ends before the first of the three buttons
    let nodes = seen.screen();
    let title = (nodes.all("label").into_iter())
        .find(|node| node.name == "Painel de Configurações" && seen.extents(node).1 < 40)
        .unwrap_or_else(|| panic!("the title in the title bar:\n{}", nodes.dump()));
    let (x, _, title_width, _) = seen.extents(title);
    let first_button = (nodes.all("button").into_iter())
        .map(|node| seen.extents(node))
        .filter(|(_, y, _, height)| *y < 40 && *height > 0)
        .map(|(x, ..)| x)
        .min()
        .unwrap();
    assert!(
        x + title_width <= first_button,
        "the title ends before the first button"
    );
    assert_eq!(painel.ended, None);
}

/// The title bar in both Temas, for the picture of the title's place: `titulo-<tema>.png`.
#[test]
#[ignore]
fn pictures_of_the_painels_title_bar_in_both_temas() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, _seen) = open_seen("titulo-fotos", |_| {});
    let output = koema_comp.outputs[0].clone();
    for (tema, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        camera.take(&mut koema_comp.state, &output, &format!("titulo-{tema}"));
    }
}
