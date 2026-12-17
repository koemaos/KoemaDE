//! The tooltips of the Painel de Configurações have the Tema's look the Shell's tooltips have
//! (`koema-escuro.css` and `koema-claro.css`, `tooltip`): the Painel's background, opaque, a line of
//! 1 px in its border colour, corners of 8 and the card's shadow. The tooltip is the one of the
//! button "Deixar sem atalho" of a line of the Atalhos page, with the pointer on it; judged on the
//! pixels Koema Comp draws.
use super::*;

use koema_config::appearance::ColorScheme;

/// `color` of the palette as the pixel the Painel's style sheet makes of it.
fn rgb([r, g, b, _]: [f64; 4]) -> [u8; 3] {
    [r, g, b].map(|c| (c * 255.0).round() as u8)
}

/// The monitor before the tooltip comes (the pointer on the button, a moment) and with it, RGBA.
struct Hovered {
    before: Vec<u8>,
    with: Vec<u8>,
    width: usize,
    /// Where the pointer is.
    at: (i32, i32),
}

impl Hovered {
    fn pixel(&self, frame: &[u8], x: i32, y: i32) -> [u8; 3] {
        let at = (y as usize * self.width + x as usize) * 4;
        [frame[at], frame[at + 1], frame[at + 2]]
    }

    /// The box of the pixels the tooltip changed that have exactly `color`, within 150 px of the
    /// pointer and 90 below it (where GTK puts a tooltip): where its line is.
    fn line_of(&self, color: [u8; 3]) -> Option<(i32, i32, i32, i32)> {
        let mut found: Option<(i32, i32, i32, i32)> = None;
        for y in self.at.1..self.at.1 + 90 {
            for x in self.at.0 - 150..self.at.0 + 150 {
                if self.pixel(&self.with, x, y) == color && self.pixel(&self.before, x, y) != color {
                    let (x0, y0, x1, y1) = found.unwrap_or((x, y, x, y));
                    found = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
                }
            }
        }
        found
    }
}

/// A Painel open in the Tema `shell` names, the pointer on the first "Deixar sem atalho" button of
/// the Atalhos page for a second and a half: the monitor before the tooltip comes and with it.
fn hover_the_button(
    name: &str,
    shell: &str,
    mut take: impl FnMut(&mut State, &Output, &str) -> Vec<u8>,
) -> Hovered {
    let (mut koema_comp, mut painel, config, seen) = open_seen(name, |_| {});
    let output = koema_comp.outputs[0].clone();
    std::fs::write(config.join("shell.toml"), shell).unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    koema_comp.go(&mut painel, &seen, "fechar a janela");
    // the page has scrolled to the line by then
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let nodes = seen.screen();
    let button = nodes
        .find("button", "Deixar sem atalho: Fechar a janela")
        .unwrap_or_else(|| panic!("the button in\n{}", nodes.dump()));
    // shortcut: the tree's places leave out the paddings of what is above the node (the page's 32
    // and the line's 16 at the left, the same at the top less the card's 1), as the other tests
    // that point at a control of a line do; upgrade when GTK places them right
    let (x, y, w, h) = seen.extents(button);
    let (x, y) = koema_comp.on_screen((48 + x + w / 2, 47 + y + h / 2));
    // the pointer on the button: the line of the tooltip comes after GTK's half a second
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((x - 3.0, y).into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(100));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((x, y).into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(150));
    let width = output.current_mode().unwrap().size.w as usize;
    let before = take(&mut koema_comp.state, &output, &format!("{name}-antes"));
    koema_comp.wait(&mut painel, Duration::from_millis(1700));
    let with = take(&mut koema_comp.state, &output, &format!("{name}-dica"));
    assert_eq!(painel.ended, None);
    Hovered {
        before,
        with,
        width,
        at: (x as i32, y as i32),
    }
}

#[test]
fn the_tooltips_of_the_painel_have_the_tema_look_in_both_temas() {
    for (scheme, shell) in [
        (ColorScheme::Dark, ""),
        (ColorScheme::Light, "theme = \"Koema Claro\"\n"),
    ] {
        let palette = scheme.palette();
        let hovered = hover_the_button(
            &format!("dica-{scheme:?}").to_lowercase(),
            shell,
            |state, output, _| camera::Screen::new(output).frame(state, true),
        );
        // its line of 1 px, in the border colour of the Tema: where the tooltip is
        let (x0, y0, x1, y1) = hovered
            .line_of(rgb(palette.border))
            .unwrap_or_else(|| panic!("{scheme:?}: a tooltip with a line in the Tema's border colour"));
        let middle = (x0 + x1) / 2;
        // corners of 8: the corner of the box is outside the arc, so not the line's colour
        assert_ne!(
            hovered.pixel(&hovered.with, x0, y0),
            rgb(palette.border),
            "{scheme:?}: the corner is rounded"
        );
        assert!(
            x1 - x0 > 40 && y1 - y0 > 12,
            "{scheme:?}: a tooltip's box: {x0},{y0} to {x1},{y1}"
        );
        // the background of the Painel, opaque: nothing of what is behind shows in it
        assert_eq!(
            hovered.pixel(&hovered.with, middle, y0 + 3),
            rgb(palette.background),
            "{scheme:?}: the Painel's background, opaque"
        );
        // the card's shadow, 2 px down: on the light Tema it darkens what is behind; on the dark
        // one it is a night blue at 10% over a dark page, 2 or 3 in 255 (the Painel's cards have
        // the same one)
        if scheme == ColorScheme::Light {
            // at the left, where the line below has no icon of its own
            let at = x0 + 20;
            let below = (
                hovered.pixel(&hovered.before, at, y1 + 2),
                hovered.pixel(&hovered.with, at, y1 + 2),
            );
            assert!(
                (0..3).all(|c| below.1[c] + 6 <= below.0[c]),
                "{scheme:?}: the shadow under the line, {below:?}"
            );
        }
    }
}

/// The tooltip in both Temas, the monitor before and with it: `dica-<tema>-antes.png` and
/// `dica-<tema>-dica.png`.
#[test]
#[ignore]
fn pictures_of_a_tooltip_of_the_painel_in_both_temas() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (tema, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        hover_the_button(&format!("dica-{tema}"), shell, |state, output, name| {
            camera.take(state, output, name)
        });
    }
}
