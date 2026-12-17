//! The descriptions of the level and of the speed on the Animações page are short: of one or two
//! lines each, in the window the Painel opens with on each of the two monitors the pictures of the
//! page are taken on. The list of what the speed does not reach is in the manual, not here.
use super::*;

/// The height of a line of a description (13 px of text), as the accessibility tree measures it.
const LINE: i32 = 16;

#[test]
fn the_descriptions_of_the_level_and_of_the_speed_are_of_two_lines_or_less() {
    for (name, size) in [("1280x800", (1280, 800)), ("1920x1080", (1920, 1080))] {
        let (mut koema_comp, mut painel, _config, seen) =
            open_sized(&format!("al-{}", &name[..4]), size, |_| {});
        koema_comp.go(&mut painel, &seen, "nivel das animacoes");
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        for line in ["Nível das animações", "Velocidade das animações"] {
            // the line's labels: its name, then its description (the number beside a slider is
            // the last, and no more than a line)
            let labels: Vec<_> = (page.holding("group", line).nodes().iter())
                .filter(|node| node.role == "label" && seen.extents(node).2 > 0)
                .map(|node| (node.name.clone(), seen.extents(node).3))
                .collect();
            let (text, height) = &labels[1];
            assert!(
                *height <= 2 * LINE,
                "{name}: the description of {line:?} is {} lines: {text}",
                height / LINE
            );
        }
        assert_eq!(painel.ended, None);
    }
}

/// The Animações page on each monitor in both Temas, the preview held in the middle of its run:
/// `animacoes-<monitor>-<tema>.png`.
#[test]
#[ignore]
fn pictures_of_the_animacoes_descriptions() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (name, size) in [("1280x800", (1280, 800)), ("1920x1080", (1920, 1080))] {
        let (mut koema_comp, mut painel, config, seen) =
            open_sized(&format!("al-{}", &name[..4]), size, |runtime_dir| {
                std::fs::write(runtime_dir.join("motion-preview-at"), "700").unwrap();
            });
        let output = koema_comp.outputs[0].clone();
        for (tema, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
            std::fs::write(config.join("shell.toml"), shell).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            koema_comp.go(&mut painel, &seen, "nivel das animacoes");
            // the highlight the search leaves on the line lasts two seconds
            koema_comp.wait(&mut painel, Duration::from_millis(2800));
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("animacoes-{name}-{tema}"),
            );
        }
    }
}
