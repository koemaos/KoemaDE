//! The Ilha's network Widget with no connection, judged on the pixels the compositor draws: in
//! alto contraste its icon (two arrows and a cross) is drawn in the full colour of the text, as
//! every other item of the Ilha is; the icon theme draws the arrows dimmed, which alto contraste
//! has no use for.

use super::*;
use crate::pictures::with_scheme;

const SIZE: (i32, i32) = (1280, 720);

/// What the Widget "Rede" of the Ilha draws, with no network service at all: how many of its
/// pixels are not the Ilha's background, and how many of those are `text`, give or take 24 in each
/// channel.
fn drawn_and_solid(name: &str, scheme: &str, accessibility: &str, text: [u8; 3]) -> (usize, usize) {
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"network\"]\n");
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("shell.toml"), with_scheme(scheme, "")).unwrap();
    std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
    let seen = Seen::start(&format!("shell-{name}"));
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koema_comp.idle(&mut shell);
    let bar = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1))[0][0].geometry;
    let screen = koema_comp.read_screen(&mut shell, &seen);
    let ilha = island_window(&screen, "main", "headless-1");
    let nodes = ilha.nodes();
    let button = (nodes.iter())
        .find(|node| node.role == "button" && node.name.starts_with("Rede"))
        .unwrap_or_else(|| panic!("the network Widget is on the Ilha: {}", screen.dump()));
    let (x, y, width, height) = seen.extents(button);
    let part = Rectangle::new((bar.loc.x + x, bar.loc.y + y).into(), (width, height).into());
    let mut frames = camera::Screen::new(&output);
    let frame = frames.frame(&mut koema_comp.state, true);
    let pixels: Vec<[u8; 3]> = crop(&frame, SIZE.0, part)
        .chunks(4)
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut counts = std::collections::HashMap::new();
    for pixel in &pixels {
        *counts.entry(*pixel).or_insert(0usize) += 1;
    }
    let background = counts.into_iter().max_by_key(|(_, n)| *n).unwrap().0;
    let far = |a: [u8; 3], b: [u8; 3], by: u8| (0..3).any(|i| a[i].abs_diff(b[i]) > by);
    let drawn: Vec<_> = pixels.iter().filter(|p| far(**p, background, 40)).collect();
    let solid = drawn.iter().filter(|p| !far(***p, text, 24)).count();
    eprintln!("{name}: drawn {} solid {solid}", drawn.len());
    (drawn.len(), solid)
}

/// Alto contraste, in each Tema: the icon of the network with no connection is, but for the soft
/// edge of its lines, all in the colour of the text. Outside alto contraste it is left as the icon
/// theme draws it, the arrows dimmed.
#[test]
fn the_network_icon_with_no_connection_is_all_in_the_colour_of_the_text_in_alto_contraste() {
    const HIGH_CONTRAST: &str = "[accessibility]\nhigh_contrast = true\n";
    // the Tema's scheme, the text of its alto contraste and the text of the Tema itself
    for (scheme, high, normal) in [
        ("dark", [255, 255, 255], [241, 244, 248]),
        ("light", [0, 0, 0], [27, 31, 36]),
    ] {
        let (drawn, solid) = drawn_and_solid(&format!("rede-ac-{scheme}"), scheme, HIGH_CONTRAST, high);
        assert!(drawn > 40, "{scheme}: the icon is drawn ({drawn})");
        assert!(
            solid * 10 >= drawn * 7,
            "{scheme}: {solid} of the {drawn} pixels of the icon are the colour of the text"
        );
        let (drawn, solid) = drawn_and_solid(&format!("rede-normal-{scheme}"), scheme, "", normal);
        assert!(drawn > 40, "{scheme}: the icon is drawn ({drawn})");
        assert!(
            solid * 10 < drawn * 7,
            "{scheme} outside alto contraste the arrows stay dimmed ({solid} of {drawn})"
        );
    }
}
