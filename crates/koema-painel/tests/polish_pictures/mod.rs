//! Pictures of the finishing work on the Painel's pages, `#[ignore]`d and not compared: the
//! Galeria de Widgets' preview (its Widgets, its bar of scrolling and the mark of a drop, held
//! while a Widget is dragged), the search (its results, the sidebar under them, a dimmed option it
//! leads to), the Animações page with a locked control, the Barra de Tarefas' preview and the
//! Monitores page, in both Temas, at the text's usual size, at 1.5 and in alto contraste, in the
//! window the Painel opens with on a 1280x800 and on a 1920x1080 monitor. Run with the folder for
//! the PNGs in `KOEMA_PICTURES`; the same tests make the pictures of before and after.
use koema_config::appearance::ColorScheme;

use super::*;

/// The monitors the pictures are on, by name, and their sizes.
const MONITORS: [(&str, (i32, i32)); 2] = [("1280x800", (1280, 800)), ("1920x1080", (1920, 1080))];

/// The looks a monitor is seen in: all four on the small one, the two Temas on the large one.
fn looks_on(size: (i32, i32)) -> Vec<(&'static str, &'static str, &'static str)> {
    LOOKS
        .into_iter()
        .take(if size.0 < 1500 { 4 } else { 2 })
        .collect()
}

/// Three sample apps of the test's own folder, pinned to the Barra de Tarefas, so that a picture
/// of a page that shows the pinned apps does not show the apps of the machine it is taken on.
pub(super) fn sample_apps(runtime_dir: &Path) {
    let applications = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&applications).unwrap();
    let apps = [
        ("navegador", "Navegador", "web-browser"),
        ("arquivos", "Arquivos", "system-file-manager"),
        ("terminal", "Terminal", "utilities-terminal"),
    ];
    let mut ids = Vec::new();
    for (id, name, icon) in apps {
        let id = format!("koema-amostra-{id}.desktop");
        let entry = format!("[Desktop Entry]\nType=Application\nName={name}\nIcon={icon}\nExec=true\n");
        std::fs::write(applications.join(&id), entry).unwrap();
        ids.push(id);
    }
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    koema_shell::pinned::write(&config, &ids).unwrap();
}

/// A Painel open on a monitor of `size`, after `files` (name and text) were put in its folder of
/// configuration. The names are short: the Painel's socket is in the test's folder, and a
/// socket's path is at most 107 bytes.
fn open_with(name: &str, size: (i32, i32), files: &[(&str, &str)]) -> (KoemaComp, Painel, PathBuf, Seen) {
    open_sized(name, size, |runtime_dir| {
        sample_apps(runtime_dir);
        // the Animações page's preview held in the middle of its run, as the page's own pictures
        std::fs::write(runtime_dir.join("motion-preview-at"), "700").unwrap();
        for (file, text) in files {
            std::fs::write(runtime_dir.join("config/koema").join(file), text).unwrap();
        }
    })
}

/// Puts the look `look` of [`LOOKS`] in the folder of configuration, with `motion` after the
/// accessibility's table, and waits for the Painel to follow it.
fn put_on(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    config: &Path,
    look: (&str, &str, &str),
    motion: &str,
) {
    std::fs::write(config.join("appearance.toml"), format!("{}{motion}", look.1)).unwrap();
    std::fs::write(config.join("shell.toml"), look.2).unwrap();
    koema_comp.wait(painel, Duration::from_secs(2));
}

/// The Ilha's preview and a Widget dragged: the Widget held over the preview's middle, then over
/// its right edge, for the mark of where it would land and for the preview to scroll by itself.
#[test]
#[ignore]
fn pictures_of_the_galeria_preview() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (monitor, size) in MONITORS {
        // an Ilha that fits the column, and one that is wider than it
        for (kind, island) in [("ps", ILHA_PADRAO), ("pw", ILHA_MUITOS)] {
            let (mut koema_comp, mut painel, config, seen) = open_with(
                &format!("{kind}-{}", &monitor[..4]),
                size,
                &[("island.toml", island)],
            );
            for look in looks_on(size) {
                put_on(&mut koema_comp, &mut painel, &config, look, "");
                koema_comp.go(&mut painel, &seen, "ilha");
                koema_comp.rest(&mut painel, &seen);
                koema_comp.scroll_by(&mut painel, -80);
                let name = |what: &str| format!("galeria-{kind}-{monitor}-{}-{what}", look.0);
                shoot(&mut koema_comp, &mut painel, &mut camera, &name("previa"));
                let page = koema_comp.read(&mut painel, &seen);
                if kind == "ps" {
                    // the layout of the keyboard dragged over the title: the mark of the drop
                    let from = koema_comp.spot(
                        &seen,
                        &page,
                        "list item",
                        "Layout do teclado: Direita, posição 2 de 2",
                        (0.5, 0.5),
                    );
                    let to = koema_comp.spot(
                        &seen,
                        &page,
                        "list item",
                        "Título da janela ativa: Centro, posição 1 de 1",
                        (0.25, 0.5),
                    );
                    koema_comp.drag_to(&mut painel, from, to);
                    shoot(&mut koema_comp, &mut painel, &mut camera, &name("marca"));
                    // back where it started, and let go: nothing is written
                    koema_comp.drag_to(&mut painel, to, from);
                } else {
                    // the Áreas de Trabalho dragged to the right edge of the preview and held
                    let from = koema_comp.spot(
                        &seen,
                        &page,
                        "list item",
                        "Áreas de Trabalho: Esquerda, posição 1 de 1",
                        (0.5, 0.5),
                    );
                    let stage = seen.extents(page.find("group", "Prévia da Ilha").unwrap());
                    let to = (koema_comp.on_screen((41 + stage.0 + stage.2 - 16, 0)).0, from.1);
                    koema_comp.drag_to(&mut painel, from, to);
                    shoot(&mut koema_comp, &mut painel, &mut camera, &name("borda-1"));
                    koema_comp.wait(&mut painel, Duration::from_secs(2));
                    shoot(&mut koema_comp, &mut painel, &mut camera, &name("borda-2"));
                    koema_comp.drag_to(&mut painel, to, from);
                }
                let before = std::fs::read_to_string(config.join("island.toml")).unwrap();
                koema_comp.release(&mut painel, &config.join("island.toml"), &before);
                std::fs::write(config.join("island.toml"), island).unwrap();
                koema_comp.wait(&mut painel, Duration::from_secs(2));
            }
        }
    }
}

/// The search: its results with the sidebar beside them, a result chosen, a dimmed option it
/// leads to, and the Galeria's choice of bar with two bars.
#[test]
#[ignore]
fn pictures_of_the_search_finishing() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (monitor, size) in MONITORS {
        let name = format!("pb-{}", &monitor[..4]);
        let files = [("island.toml", DUAS_BARRAS)];
        let (mut koema_comp, mut painel, config, seen) = open_with(&name, size, &files);
        for look in looks_on(size) {
            // the level "nenhuma" dims the speed and the minimising
            put_on(
                &mut koema_comp,
                &mut painel,
                &config,
                look,
                "[motion]\nlevel = \"none\"\n",
            );
            let name = |what: &str| format!("busca-{monitor}-{}-{what}", look.0);
            for (search, what) in [("cor", "resultados"), ("barra", "barra")] {
                koema_comp.chord(&mut painel, &[CTRL, F]);
                koema_comp.focus_on(&mut painel, &seen, SEARCH);
                koema_comp.type_text(&mut painel, search);
                koema_comp.until(&mut painel, &seen, "the results", |page| {
                    results_of(page).is_some_and(|shown| !shown.is_empty())
                });
                shoot(&mut koema_comp, &mut painel, &mut camera, &name(what));
                // the first result chosen: the sidebar says the page
                koema_comp.type_key(&mut painel, ENTER);
                shoot_after(
                    &mut koema_comp,
                    &mut painel,
                    &mut camera,
                    &name(&format!("{what}-escolhido")),
                    600,
                );
            }
            koema_comp.search(&mut painel, &seen, "velocidade das animacoes");
            shoot_after(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &name("esmaecida"),
                2800,
            );
            std::fs::write(config.join("appearance.toml"), "").unwrap();
        }
    }
}

/// The Animações page with its controls locked, and the old keys' lines: `nenhuma` (the speed and
/// the minimising dimmed), `menos-movimento` (all of them dimmed), `chaves-antigas` (the old
/// keys, a dimmed minimising).
#[test]
#[ignore]
fn pictures_of_the_animacoes_page_dimmed() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let states = [
        ("nenhuma", "[motion]\nlevel = \"none\"\nspeed = 2\n", "", ""),
        (
            "menos-movimento",
            "[motion]\nlevel = \"all\"\nspeed = 0.5\n",
            "",
            "[accessibility]\nreduce_motion = true\n",
        ),
        (
            "chaves-antigas",
            "[motion]\nspeed = 1.5\n",
            "[animations]\nenabled = false\nduration_factor = 2.5\n",
            "",
        ),
    ];
    for (monitor, size) in MONITORS {
        let name = format!("pa-{}", &monitor[..4]);
        let (mut koema_comp, mut painel, config, seen) = open_with(&name, size, &[]);
        for look in looks_on(size) {
            for (state, motion, old_keys, accessibility) in states {
                let text = |keys: &str| match accessibility.is_empty() {
                    true => format!("{keys}{motion}"),
                    false => format!(
                        "{accessibility}{}{motion}",
                        keys.trim_start_matches("[accessibility]\n")
                    ),
                };
                std::fs::write(config.join("appearance.toml"), text(look.1)).unwrap();
                std::fs::write(config.join("shell.toml"), look.2).unwrap();
                std::fs::write(config.join("koema-comp.toml"), old_keys).unwrap();
                koema_comp.wait(&mut painel, Duration::from_secs(2));
                // not `go`: with "Menos movimento" every line is dimmed, and the keyboard has
                // nowhere to go from the search
                koema_comp.search(&mut painel, &seen, "nivel das animacoes");
                shoot_after(
                    &mut koema_comp,
                    &mut painel,
                    &mut camera,
                    &format!("animacoes-{monitor}-{}-{state}", look.0),
                    2800,
                );
                koema_comp.scroll_the_page(&mut painel, 10);
                shoot(
                    &mut koema_comp,
                    &mut painel,
                    &mut camera,
                    &format!("animacoes-{monitor}-{}-{state}-fim", look.0),
                );
            }
        }
    }
}

/// What is off on other pages than Animações: the Galeria of an Ilha with an error in its file (all
/// its switches off), the Mouse e touchpad page in the window mode (its sliders and switches off,
/// with no way to unlock them), and a search that leads to one of those, where the keyboard stays
/// on the line.
#[test]
#[ignore]
fn pictures_of_the_dimmed_lines_of_other_pages() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (monitor, size) in MONITORS {
        let files = [("island.toml", "[[bar]\nname = \"desk\"\n")];
        let (mut koema_comp, mut painel, config, seen) =
            open_with(&format!("pe-{}", &monitor[..4]), size, &files);
        for look in looks_on(size) {
            put_on(&mut koema_comp, &mut painel, &config, look, "");
            let name = |what: &str| format!("esmaecido-{monitor}-{}-{what}", look.0);
            // the Galeria all off, with its way out above it, and the keyboard there
            koema_comp.search(&mut painel, &seen, "pilha da janela");
            shoot_after(&mut koema_comp, &mut painel, &mut camera, &name("galeria"), 600);
            // a page of switches and sliders that are off, and a search to one: the keyboard on its line
            koema_comp.search(&mut painel, &seen, "mouse e touchpad");
            shoot(&mut koema_comp, &mut painel, &mut camera, &name("mouse"));
            koema_comp.chord(&mut painel, &[CTRL, F]);
            koema_comp.focus_on(&mut painel, &seen, SEARCH);
            koema_comp.type_text(&mut painel, "mouse para canhotos");
            koema_comp.type_key(&mut painel, ENTER);
            shoot_after(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &name("mouse-linha"),
                600,
            );
            // the ring of the keyboard alone, the highlight the search leaves long gone
            shoot_after(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &name("mouse-anel"),
                1800,
            );
            // Tab leaves the line
            koema_comp.type_key(&mut painel, TAB);
            shoot_after(&mut koema_comp, &mut painel, &mut camera, &name("mouse-tab"), 300);
        }
    }
}

/// The Barra de Tarefas' preview, on the Barra de Tarefas page and on the Temas page.
#[test]
#[ignore]
fn pictures_of_the_barra_preview() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (monitor, size) in MONITORS {
        let (mut koema_comp, mut painel, config, seen) =
            open_with(&format!("pt-{}", &monitor[..4]), size, &[]);
        for look in looks_on(size) {
            put_on(&mut koema_comp, &mut painel, &config, look, "");
            for (page, what) in [("barra de tarefas", "barra"), ("temas", "temas")] {
                koema_comp.search(&mut painel, &seen, page);
                shoot(
                    &mut koema_comp,
                    &mut painel,
                    &mut camera,
                    &format!("previa-{monitor}-{}-{what}", look.0),
                );
            }
        }
    }
}

/// A list that opens on another page than Monitores: the clock's format on the Barra de Tarefas
/// page, as a rule for the mark of the chosen item that is every list's.
#[test]
#[ignore]
fn pictures_of_a_list_that_opens_on_another_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (monitor, size) in MONITORS {
        let (mut koema_comp, mut painel, config, seen) =
            open_with(&format!("pl-{}", &monitor[..4]), size, &[]);
        for look in looks_on(size) {
            put_on(&mut koema_comp, &mut painel, &config, look, "");
            koema_comp.go(&mut painel, &seen, "relogio");
            koema_comp.type_key(&mut painel, SPACE);
            koema_comp.wait(&mut painel, Duration::from_millis(500));
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("lista-{monitor}-{}-relogio", look.0),
            );
            koema_comp.type_key(&mut painel, ESC);
        }
    }
}

/// The Monitores page: one monitor, then two, and a list of resolutions open.
#[test]
#[ignore]
fn pictures_of_the_monitores_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (monitor, size) in MONITORS {
        let (mut koema_comp, mut painel, config, seen) =
            open_with(&format!("pm-{}", &monitor[..4]), size, &[]);
        // a monitor of the real session: in the window mode only the scale is changeable
        koema_comp.state.window_mode = false;
        for look in looks_on(size) {
            put_on(&mut koema_comp, &mut painel, &config, look, "");
            koema_comp.go(&mut painel, &seen, "monitores");
            koema_comp.until(&mut painel, &seen, "the monitor's card", |page| {
                page.inside("grid cell", "headless-1").all("combo box").len() == 5
            });
            let name = |what: &str| format!("monitores-{monitor}-{}-{what}", look.0);
            shoot(&mut koema_comp, &mut painel, &mut camera, &name("um"));
            // the list of resolutions, open
            // the keyboard is on the drawing of the monitors, and the first list is the next stop
            koema_comp.type_key(&mut painel, TAB);
            koema_comp.type_key(&mut painel, SPACE);
            koema_comp.wait(&mut painel, Duration::from_millis(500));
            shoot(&mut koema_comp, &mut painel, &mut camera, &name("lista"));
            koema_comp.type_key(&mut painel, ESC);
        }
        // a second monitor, of another size
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Headless".into(),
            serial_number: "7".into(),
        };
        let mode = Mode {
            size: (1280, 720).into(),
            refresh: 60_000,
        };
        let second = koema_comp
            .state
            .add_output("headless-7".into(), properties, mode, Transform::Normal);
        koema_comp.outputs.push(second);
        koema_comp.until_within(
            &mut painel,
            &seen,
            Duration::from_secs(10),
            "the second card",
            |page| page.inside("grid cell", "headless-7").all("combo box").len() == 5,
        );
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("monitores-{monitor}-dois"),
        );
    }
}

// The finishing's tests, with the pictures that show it.

/// The Ilha of the preview under a Widget dragged to the edge of its frame: a preview wider than
/// its frame scrolls by itself, and a Widget can be dropped on one that began out of view.
#[test]
fn a_widget_dragged_to_the_edge_of_a_wide_preview_scrolls_it_to_what_was_out_of_view() {
    let (mut koema_comp, mut painel, config, seen) =
        open_with("pw-borda", (1920, 1080), &[("island.toml", ILHA_MUITOS)]);
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    let (first, last) = (
        "Áreas de Trabalho: Esquerda, posição 1 de 1",
        "Layout do teclado: Direita, posição 1 de 1",
    );
    let page = koema_comp.read(&mut painel, &seen);
    let stage = seen.extents(page.find("group", "Prévia da Ilha").unwrap());
    let left_at = |page: &seen::Screen| seen.extents(page.find("list item", last).unwrap()).0;
    let out_of_view = left_at(&page);
    assert!(
        out_of_view > stage.0 + stage.2,
        "the Widget is out of view: {out_of_view} in a frame to {}",
        stage.0 + stage.2
    );
    // the first Widget taken to the right edge of the frame and held there
    let from = koema_comp.spot(&seen, &page, "list item", first, (0.5, 0.5));
    let edge = (koema_comp.on_screen((41 + stage.0 + stage.2 - 16, 0)).0, from.1);
    koema_comp.drag_to(&mut painel, from, edge);
    let page = koema_comp.until(&mut painel, &seen, "the last Widget in view", |page| {
        left_at(page) + 20 < stage.0 + stage.2
    });
    // and dropped on it: the Zona it was out of view in has it
    let on = koema_comp.spot(&seen, &page, "list item", last, (0.75, 0.5));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(on.into(), time);
    koema_comp.wait(&mut painel, Duration::from_millis(300));
    let before = std::fs::read_to_string(&file).unwrap();
    koema_comp.release(&mut painel, &file, &before);
    let bars = zonas(&config);
    assert!(bars[0][0].is_empty(), "{bars:?}");
    assert_eq!(
        &bars[0][2],
        &strings(&["keyboard_layout", "workspaces"]),
        "{bars:?}"
    );
}

/// A Widget held at the edge until the preview has scrolled and let go without the pointer moving:
/// the drop is where the pointer is, in the Zona that scrolled under it, or nowhere, and never the
/// Zona that was under it before the preview moved.
#[test]
fn a_widget_let_go_at_the_edge_after_the_preview_scrolled_lands_under_the_pointer_or_nowhere() {
    let (mut koema_comp, mut painel, config, seen) =
        open_with("pw-solto", (1920, 1080), &[("island.toml", ILHA_MUITOS)]);
    let file = config.join("island.toml");
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    let (first, last) = (
        "Áreas de Trabalho: Esquerda, posição 1 de 1",
        "Layout do teclado: Direita, posição 1 de 1",
    );
    let page = koema_comp.read(&mut painel, &seen);
    let stage = seen.extents(page.find("group", "Prévia da Ilha").unwrap());
    let left_at = |page: &seen::Screen| seen.extents(page.find("list item", last).unwrap()).0;
    let from = koema_comp.spot(&seen, &page, "list item", first, (0.5, 0.5));
    let edge = (koema_comp.on_screen((41 + stage.0 + stage.2 - 16, 0)).0, from.1);
    koema_comp.drag_to(&mut painel, from, edge);
    koema_comp.until(&mut painel, &seen, "the last Widget in view", |page| {
        left_at(page) + 20 < stage.0 + stage.2
    });
    let before = std::fs::read_to_string(&file).unwrap();
    // no motion between the scroll and the release
    let after = koema_comp.release(&mut painel, &file, &before);
    let bars = zonas(&config);
    let moved = after != before;
    eprintln!("let go at the edge, with no motion: moved {moved}, the bars {bars:?}");
    assert!(
        !moved || (bars[0][0].is_empty() && bars[0][2].contains(&"workspaces".to_owned())),
        "let go under the Direita, it went elsewhere: {bars:?}"
    );
}

/// The sidebar chooses no page while the results of a search are what the window shows, and the
/// page that was chosen is chosen again when the search ends.
#[test]
fn no_page_of_the_sidebar_is_chosen_while_the_results_are_shown() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-lateral", |_| {});
    koema_comp.go(&mut painel, &seen, "nivel das animacoes");
    koema_comp.until(&mut painel, &seen, "the Animações page", |page| {
        chosen_pages(page) == ["Animações"]
    });
    for (end, what) in [(ESC, "Esc"), (BACKSPACE, "the text erased")] {
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.type_text(&mut painel, "cor");
        let page = koema_comp.until(&mut painel, &seen, "the results", |page| {
            results_of(page).is_some_and(|shown| shown.len() > 1)
        });
        assert_eq!(chosen_pages(&page), Vec::<String>::new(), "{}", page.dump());
        // ended by Esc, or by erasing what was typed: the page of before is back
        match end {
            BACKSPACE => (0..3).for_each(|_| koema_comp.type_key(&mut painel, BACKSPACE)),
            _ => koema_comp.type_key(&mut painel, end),
        }
        koema_comp.until(
            &mut painel,
            &seen,
            &format!("the page back with {what}"),
            |page| chosen_pages(page) == ["Animações"] && results_of(page).is_none(),
        );
    }
    // a result chosen: its page is the one chosen
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "cor");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the page of the result", |page| {
        chosen_pages(page) == ["Aparência"] && results_of(page).is_none()
    });
}

/// The Barra de Tarefas' preview in the light Tema has clean corners: its stage is dark blue, and
/// where the corner's rounding cuts the translucent light bar off, the stage showed at its edge as
/// a rim of pixels darker than the bar, alternating with lighter ones (a jagged corner).
#[test]
fn the_corners_of_the_bars_preview_have_no_dark_edge_of_its_stage_in_the_light_tema() {
    let (mut koema_comp, mut painel, config, seen) = open_with("pt-canto", (1920, 1080), &[]);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    put_on(&mut koema_comp, &mut painel, &config, LOOKS[1], "");
    koema_comp.go(&mut painel, &seen, "barra de tarefas");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    let (x, y, w, h) = seen.extents(page.find("group", "Prévia da Barra de Tarefas").unwrap());
    let (left, top) = koema_comp.on_screen((32 + x, 32 + y));
    let (left, top) = (left as usize, top as usize);
    let (right, bottom) = (left + w as usize, top + h as usize);
    let rgba = screen.frame(&mut koema_comp.state, true);
    eprintln!("the bar's preview is from ({left}, {top}) to ({right}, {bottom})");
    // the bar's own colour, inside it
    let fill = pixel_of(&rgba, width, (left + 100, top + 20));
    let dark = dark_rim(&rgba, width, (left, top, right, bottom), fill);
    assert!(
        dark.is_empty(),
        "dark pixels at the corners of the bar's preview: {dark:?}"
    );
}

/// The pixels in the square of 10 px at each corner of the box `(left, top, right, bottom)` that
/// are darker than `fill` by a good step: the rim of the stage's colour, under the bar's
/// translucency, at the rounding.
fn dark_rim(
    rgba: &[u8],
    width: usize,
    (left, top, right, bottom): (usize, usize, usize, usize),
    fill: [u8; 3],
) -> Vec<(usize, usize, [u8; 3])> {
    let mut dark = Vec::new();
    for (from_x, from_y) in [
        (left, top),
        (right - 10, top),
        (left, bottom - 10),
        (right - 10, bottom - 10),
    ] {
        for row in from_y..from_y + 10 {
            for column in from_x..from_x + 10 {
                let colour = pixel_of(rgba, width, (column, row));
                if colour.iter().zip(fill).all(|(a, b)| a.saturating_add(12) < b) {
                    dark.push((column, row, colour));
                }
            }
        }
    }
    dark
}

/// The samples of the Temas page, one bar in each Tema, have clean corners too, the light one
/// among them (they have no border to hide the rim under).
#[test]
fn the_corners_of_the_tema_samples_have_no_dark_edge_of_their_stage_either() {
    let (mut koema_comp, mut painel, config, seen) = open_with("pt-amostra", (1920, 1080), &[]);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    put_on(&mut koema_comp, &mut painel, &config, LOOKS[1], "");
    koema_comp.go(&mut painel, &seen, "temas");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    let row = page.inside("toggle button", "Koema Claro");
    let sizes: Vec<_> = row.nodes().iter().map(|node| seen.extents(node)).collect();
    let (button, content) = (sizes[0], sizes[1]);
    // after the name of the Tema, the sample is the first thing as wide as half the row
    let (x, y, w, h) = *sizes[2..]
        .iter()
        .find(|size| size.2 * 2 > content.2)
        .expect("the sample");
    let rgba = screen.frame(&mut koema_comp.state, true);
    // the sizes are right, and the places are told without the padding of the card around: the row
    // is found by the edge it has for being the Tema chosen, 2 px of the accent inside its border
    let (near_x, near_y) = koema_comp.on_screen((32 + x + w - 20, 32 + y + h / 2));
    let (near_x, near_y) = (near_x as usize, near_y as usize);
    let accent = |at: (usize, usize)| {
        let [red, _, blue] = pixel_of(&rgba, width, at);
        blue > red.saturating_add(100)
    };
    let above = (near_y - 60..near_y)
        .rev()
        .find(|row| accent((near_x, *row)))
        .expect("the row's top edge");
    let beside = (near_x..near_x + 60)
        .find(|column| accent((*column, near_y)))
        .expect("the row's right edge");
    let padding = ((button.2 - content.2) / 2, (button.3 - content.3) / 2);
    let (right, top) = (beside + 3 - padding.0 as usize, above - 2 + padding.1 as usize);
    let (left, bottom) = (right - w as usize, top + h as usize);
    let fill = pixel_of(&rgba, width, (left + 100, top + 20));
    eprintln!("the sample is from ({left}, {top}) to ({right}, {bottom})");
    let dark = dark_rim(&rgba, width, (left, top, right, bottom), fill);
    assert!(
        dark.is_empty(),
        "dark pixels at the corners of the Koema Claro sample: {dark:?}"
    );
}

/// The section of a monitor is as wide as the column, with one monitor and with two, one under the
/// other: its lines (a name, what it is for, a list) need the width of a line of the rule, which half
/// the column does not give.
#[test]
fn the_card_of_a_monitor_is_as_wide_as_the_drawing_above_it() {
    let (mut koema_comp, mut painel, _, seen) = open_with("pm-largura", (1920, 1080), &[]);
    // a monitor of the real session: in the window mode only the scale is changeable
    koema_comp.state.window_mode = false;
    koema_comp.go(&mut painel, &seen, "monitores");
    let lists = |page: &seen::Screen, monitor: &str| page.inside("grid cell", monitor).all("combo box").len();
    let page = koema_comp.until(&mut painel, &seen, "the monitor's card", |page| {
        lists(page, "headless-1") == 5
    });
    let width =
        |page: &seen::Screen, monitor: &str| seen.extents(&page.inside("grid cell", monitor).nodes()[0]).2;
    // the column is 720 px wide, in a window of 1280
    let one = width(&page, "headless-1");
    assert!(
        one >= 716,
        "the card of the only monitor is {one} px wide, in a column of 720"
    );
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "7".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koema_comp
        .state
        .add_output("headless-7".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(second);
    let page = koema_comp.until_within(
        &mut painel,
        &seen,
        Duration::from_secs(10),
        "the second card",
        |page| lists(page, "headless-7") == 5,
    );
    let (first, second) = (width(&page, "headless-1"), width(&page, "headless-7"));
    assert!(
        first >= 716 && second >= 716,
        "two sections of {first} and {second} px, in a column of 720"
    );
}

/// With two monitors of different sizes and the pointer on the second, the window opens at the size
/// for the second, as the compositor places it there, and not at the size for the first monitor
/// the display lists, which was the one measured when the window did not exist yet.
#[test]
fn the_window_opens_at_the_size_of_the_monitor_it_opens_on() {
    let name = "janela-dois";
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    let log = runtime_dir.join("painel.log");
    let mut koema_comp = KoemaComp::new();
    let first = koema_comp.outputs[0].clone();
    koema_comp.state.resize_output(&first, (1920, 1080).into());
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1366, 768).into(),
        refresh: 60_000,
    };
    let second = koema_comp
        .state
        .add_output("headless-2".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(second.clone());
    koema_comp.state.window_mode = false;
    // the pointer in the middle of the second monitor
    let area = koema_comp.state.space.output_geometry(&second).unwrap();
    let middle = (
        f64::from(area.loc.x + area.size.w / 2),
        f64::from(area.loc.y + area.size.h / 2),
    );
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(middle.into(), time);
    let seen = Seen::start(name);
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, true, Some(&seen));
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    let window = koema_comp.state.space.elements().next().unwrap();
    let window = koema_comp.state.space.element_geometry(window).unwrap();
    // the size the rule gives a monitor of 1366 x 768 (`the_window_fits_a_small_monitor`), on that monitor
    assert_eq!(
        window.size,
        (1171, 604).into(),
        "{window:?}, the second monitor at {area:?}"
    );
    assert!(area.contains_rect(window), "{window:?} is not on {area:?}");

    // a size the person gave it (the compositor's configure, as a drag of the edge makes one) stays
    // as it is: the opening size is asked for once
    let element = koema_comp.state.space.elements().next().unwrap().clone();
    let toplevel = element.toplevel().unwrap();
    toplevel.with_pending_state(|state| state.size = Some((1000, 500).into()));
    toplevel.send_configure();
    koema_comp.wait(&mut painel, Duration::from_secs(3));
    let window = koema_comp.state.space.element_geometry(&element).unwrap();
    assert_eq!(
        window.size,
        (1000, 500).into(),
        "the window went back to {window:?}"
    );
}

/// How far a colour is from grey: the widest difference between its channels.
fn chroma(c: [u8; 3]) -> u8 {
    c.iter().max().unwrap() - c.iter().min().unwrap()
}

/// A control that is off looks off as a whole: with the level "Nenhuma" the speed's slider has no
/// filled track in the accent, and the minimising's chosen option no fill in it, and the chosen
/// one's text is read all the same (4.5 to 1 or more, on its fill), in each look.
#[test]
fn a_control_that_is_off_has_no_accent_and_its_chosen_option_is_read() {
    let (mut koema_comp, mut painel, config, seen) = open_with("pa-esmaecido", (1920, 1080), &[]);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    for look in LOOKS {
        put_on(
            &mut koema_comp,
            &mut painel,
            &config,
            look,
            "[motion]\nlevel = \"none\"\nspeed = 2\n",
        );
        koema_comp.search(&mut painel, &seen, "nivel das animacoes");
        koema_comp.wait(&mut painel, Duration::from_millis(3000));
        // the end of the page, where the lines that are off are in view at any size of the text
        koema_comp.scroll_the_page(&mut painel, 10);
        let page = koema_comp.read(&mut painel, &seen);
        let rgba = screen.frame(&mut koema_comp.state, true);
        // the speed's slider: the column at a quarter of its length, over the height of its line
        let (x, y, w, h) = seen.extents(page.find("slider", "Velocidade das animações").unwrap());
        let (at_x, at_y) = koema_comp.on_screen((48 + x + w / 4, 47 + y + h / 2));
        let (at_x, at_y) = (at_x as usize, at_y as usize);
        let vivid = (at_y - 10..at_y + 10)
            .map(|row| chroma(pixel_of(&rgba, width, (at_x, row))))
            .max()
            .unwrap();
        eprintln!("{}: the most colour in the slider's column: {vivid}", look.0);
        assert!(
            vivid <= 40,
            "{}: the track of a slider that is off is {vivid} from grey",
            look.0
        );
        // the minimising's chosen option: its fill and its text
        let (x, y, w, h) = seen.extents(page.find("toggle button", "Encolher").unwrap());
        let (left, top) = koema_comp.on_screen((48 + x, 47 + y));
        let (left, top) = (left as usize, top as usize);
        let button: Vec<[u8; 3]> = (top..top + h as usize)
            .flat_map(|row| (left..left + w as usize).map(move |column| (column, row)))
            .map(|at| pixel_of(&rgba, width, at))
            .collect();
        // the fill is what most of the button is
        let fill = *button
            .iter()
            .max_by_key(|c| button.iter().filter(|o| *o == *c).count())
            .unwrap();
        let text = *button
            .iter()
            .max_by(|a, b| contrast(fill, **a).total_cmp(&contrast(fill, **b)))
            .unwrap();
        // the text's colour is the palette's (the sheet gives a chosen option, off, the text colour
        // whole): what a picture shows of it is the strokes' anti-aliased pixels, never quite that
        let scheme = if look.0 == "claro" {
            ColorScheme::Light
        } else {
            ColorScheme::Dark
        };
        let palette = match look.0 {
            "alto-contraste" => scheme.high_contrast_palette(),
            _ => scheme.palette(),
        };
        let channel = |c: f64| (c * 255.0).round() as u8;
        let painted = [
            channel(palette.text[0]),
            channel(palette.text[1]),
            channel(palette.text[2]),
        ];
        eprintln!(
            "{}: the chosen option, off, is {fill:?}; its text {painted:?}: {:.2} to 1 (the strokes' own pixels reach {text:?}, {:.2} to 1)",
            look.0,
            contrast(fill, painted),
            contrast(fill, text)
        );
        assert!(
            chroma(fill) <= 40,
            "{}: the chosen option, off, is filled {fill:?}",
            look.0
        );
        assert!(
            contrast(fill, painted) >= 4.5,
            "{}: its text {painted:?} on {fill:?}: {:.2} to 1",
            look.0,
            contrast(fill, painted)
        );
        // and the text is the palette's text colour, not the dimmed colour a label that is off gets
        // (the Painel's rule for them): its strokes reach what the strokes of a text of the text
        // colour reach on a control that is on (the level's "Todas"); at the larger text that line
        // is out of view, with the page at its end, and there is no such comparison
        if look.0 == "texto-grande" {
            continue;
        }
        let (x, y, w, h) = seen.extents(page.find("toggle button", "Todas").unwrap());
        let (left, top) = koema_comp.on_screen((48 + x, 47 + y));
        let (left, top) = (left as usize, top as usize);
        let on: Vec<[u8; 3]> = (top..top + h as usize)
            .flat_map(|row| (left..left + w as usize).map(move |column| (column, row)))
            .map(|at| pixel_of(&rgba, width, at))
            .collect();
        let on_fill = *on
            .iter()
            .max_by_key(|c| on.iter().filter(|o| *o == *c).count())
            .unwrap();
        let on_text = *on
            .iter()
            .max_by(|a, b| contrast(on_fill, **a).total_cmp(&contrast(on_fill, **b)))
            .unwrap();
        assert!(
            text.iter().zip(on_text).all(|(a, b)| a.abs_diff(b) <= 24),
            "{}: the chosen option's text reaches {text:?} on {fill:?}; the same text on a control that is on reaches {on_text:?}",
            look.0
        );
    }
}

/// The most colour (`chroma`) of the pixels of the row `middle` within 16 px of `left`, as the
/// monitor draws them, drawn again every 100 ms until `done` accepts it or 10 s have gone: the
/// Painel draws on a clock of its own, and on a machine at work its frame comes later than any
/// wait fixed beforehand, so what the picture says is what it says once it has had its time.
fn edge_chroma_until(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    screen: &mut camera::Screen,
    width: usize,
    (left, middle): (usize, usize),
    done: impl Fn(u8) -> bool,
) -> u8 {
    let started = Instant::now();
    loop {
        let rgba = screen.frame(&mut koema_comp.state, true);
        let edge = (left - 16..left + 16)
            .map(|column| pixel_of(&rgba, width, (column, middle)))
            .map(chroma)
            .max()
            .unwrap();
        if done(edge) || started.elapsed() > Duration::from_secs(10) {
            return edge;
        }
        koema_comp.wait(painel, Duration::from_millis(100));
    }
}

/// A dimmed line that has the keyboard itself, as a search led it there, has the ring of the
/// keyboard: a box has none from GTK. Seen in the picture, at the edge of the line, once the
/// highlight the search leaves has gone, and still there after the seconds in which GTK hides the
/// ring of a keyboard that is not used (the Painel keeps it).
#[test]
fn a_dimmed_line_that_has_the_keyboard_shows_its_ring() {
    let (mut koema_comp, mut painel, config, seen) = open_with("pa-anel", (1920, 1080), &[]);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    for look in [LOOKS[0], LOOKS[1]] {
        put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.chord(&mut painel, &[CTRL, F]);
        koema_comp.focus_on(&mut painel, &seen, SEARCH);
        koema_comp.type_text(&mut painel, "mouse para canhotos");
        koema_comp.type_key(&mut painel, ENTER);
        koema_comp.until(&mut painel, &seen, "the keyboard on the line", |page| {
            page.holding("group", "Botões trocados")
                .nodes()
                .iter()
                .any(|node| node.focused)
        });
        // the highlight of the search, 833 ms, is over; and the line is read where the page put it
        // by then: the page scrolls to it a few frames after the keyboard is there, which on a
        // loaded machine is later than the first reading. In the first look the wait is as long as
        // the one GTK, left to itself, hides the ring after
        let wait = if look.0 == LOOKS[0].0 { 8 } else { 2 };
        koema_comp.wait(&mut painel, Duration::from_secs(wait));
        let page = koema_comp.read(&mut painel, &seen);
        let (x, y, _, h) = seen.extents(page.holder("group", "Botões trocados").unwrap());
        let (left, middle) = koema_comp.on_screen((32 + x, 32 + y + h / 2));
        let at = (left as usize, middle as usize);
        let ring = edge_chroma_until(&mut koema_comp, &mut painel, &mut screen, width, at, |edge| {
            edge >= 80
        });
        assert!(
            ring >= 80,
            "{}: no ring at the edge of the line: {ring} from grey",
            look.0
        );
        // Tab takes it off the line
        koema_comp.type_key(&mut painel, TAB);
        let gone = edge_chroma_until(&mut koema_comp, &mut painel, &mut screen, width, at, |edge| {
            edge < 80
        });
        assert!(gone < 80, "{}: the ring is still there after Tab: {gone}", look.0);
    }
}

/// The calendar's Widget in the preview says the day of the calendar's own clock, which the Ilha's
/// Widget reads too, and not a day written in the code.
#[test]
fn the_calendar_in_the_preview_says_the_day_of_the_calendars_clock() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("previa-data", |runtime_dir| {
        std::fs::write(runtime_dir.join("calendar-now"), "2026-03-02T10:30:00").unwrap();
        let island = "[[bar]]\nname = \"main\"\nright = [\"calendar\"]\n";
        std::fs::write(runtime_dir.join("config/koema/island.toml"), island).unwrap();
    });
    koema_comp.go(&mut painel, &seen, "ilha");
    let day =
        koema_shell::calendar::words::short_date(koema_shell::events::time::Date::new(2026, 3, 2).unwrap());
    koema_comp.until(&mut painel, &seen, "the clock's day in the preview", |page| {
        page.says(&day)
    });
}

/// The preview's calendar and the Ilha's own on the screen, both under the same calendar clock.
/// Needs `cargo build -p koema-shell`.
#[test]
#[ignore]
fn pictures_of_the_calendar_in_the_preview_and_in_the_real_ilha() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let island = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\nright = [\"calendar\", \"volume\"]\n";
    let (mut koema_comp, mut painel, config, seen) = open_seen("pd-calendario", |runtime_dir| {
        std::fs::write(runtime_dir.join("calendar-now"), "2026-03-02T10:30:00").unwrap();
        std::fs::write(runtime_dir.join("config/koema/island.toml"), island).unwrap();
    });
    let log = config.parent().unwrap().parent().unwrap().join("painel.log");
    with_the_real_ilha(&mut koema_comp, &mut painel, &config, &log);
    koema_comp.go(&mut painel, &seen, "ilha");
    koema_comp.rest(&mut painel, &seen);
    shoot(
        &mut koema_comp,
        &mut painel,
        &mut camera,
        "calendario-previa-e-ilha",
    );
}

/// The WCAG contrast of two colours.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let light = |c: [u8; 3]| {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The colour of the pixel `(x, y)` of a picture of the monitor, `width` px wide.
fn pixel_of(rgba: &[u8], width: usize, (x, y): (usize, usize)) -> [u8; 3] {
    let at = (y * width + x) * 4;
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

/// The Ilha of the preview is told from its stage by 3 to 1 or more, in each look: its fill is
/// the Tema's own, translucent over the stage, and what sets it off is its edge. Read from the
/// pixels, along a line across the preview in the middle of the Ilha's height: the first pixel
/// that is not the stage's.
#[test]
fn the_ilha_of_the_preview_is_set_off_from_its_stage_by_three_to_one() {
    let (mut koema_comp, mut painel, config, seen) =
        open_with("pi-contraste", (1280, 800), &[("island.toml", ILHA_PADRAO)]);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    for look in LOOKS {
        put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.go(&mut painel, &seen, "ilha");
        koema_comp.rest(&mut painel, &seen);
        koema_comp.scroll_by(&mut painel, -80);
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let page = koema_comp.read(&mut painel, &seen);
        let stage = seen.extents(page.find("group", "Prévia da Ilha").unwrap());
        let chip = seen.extents(
            page.find("list item", "Áreas de Trabalho: Esquerda, posição 1 de 1")
                .unwrap(),
        );
        let rgba = screen.frame(&mut koema_comp.state, true);
        // from just inside the stage's edge to its middle, on the row of the Widgets
        let (left, row) = koema_comp.on_screen((41 + stage.0 + 6, 41 + chip.1 + chip.3 / 2));
        let (middle, _) = koema_comp.on_screen((41 + stage.0 + stage.2 / 2, 0));
        let (left, row, middle) = (left as usize, row as usize, middle as usize);
        let stage_colour = pixel_of(&rgba, width, (left, row));
        let edge = (left..middle)
            .map(|x| pixel_of(&rgba, width, (x, row)))
            .find(|colour| {
                contrast(stage_colour, *colour) > 1.2
                    || colour.iter().zip(stage_colour).any(|(a, b)| a.abs_diff(b) > 8)
            })
            .expect("the Ilha's edge");
        let seen_by = contrast(stage_colour, edge);
        eprintln!(
            "{}: the edge is {edge:?} on {stage_colour:?}, {seen_by:.2} to 1",
            look.0
        );
        assert!(
            seen_by >= 3.0,
            "{}: the Ilha's edge {edge:?} on the stage {stage_colour:?}: {seen_by:.2} to 1",
            look.0
        );
    }
}

/// The card of the results is one gap under their title, as a section is under the head of any
/// page, and not under an empty line of explanation too.
#[test]
fn the_results_card_is_one_gap_under_the_title_of_the_results() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-vao", |_| {});
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "cor");
    let page = koema_comp.until(&mut painel, &seen, "the results", |page| {
        results_of(page).is_some_and(|shown| shown.len() > 1)
    });
    let (_, title, _, title_height) = seen.extents(page.find("label", "Resultados da busca").unwrap());
    let first = (page.all("list item").into_iter())
        .find(|row| row.name.starts_with("Imagem do papel de parede, "))
        .unwrap();
    let (_, row, _, _) = seen.extents(first);
    // the row sits in the card's border and its own padding of 8, which the tree leaves out of its
    // place only in part: what is measured is the title's end to the row's start
    let gap = row - (title + title_height);
    // the name of the page over the first group is in the card, over the row: its own line and its
    // paddings (16 over and 4 under) are not the gap
    let header = (page.all("label").into_iter())
        .find(|label| label.name == "Aparência" && seen.extents(label).0 > 300)
        .expect("the name of the page over its group");
    let header = seen.extents(header).3 + 16 + 4;
    // the 24 px between the sections of a page (`layout::SECTION_GAP`) and the card's border and
    // a row's padding are all there should be
    assert!(
        gap - header <= 24 + 12,
        "{gap} px from the title to the first result, {header} of them the name of its page"
    );
}

/// The Galeria's choice of bar, which is there with two bars, is a line of the Ilha page with a
/// section of its own, so that a result says where it is.
#[test]
fn the_galerias_choice_of_bar_is_found_with_its_section() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-barra", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/island.toml"), DUAS_BARRAS).unwrap();
    });
    koema_comp.chord(&mut painel, &[CTRL, F]);
    koema_comp.type_text(&mut painel, "esta barra");
    let page = koema_comp.until(&mut painel, &seen, "the choice of bar", |page| {
        results_of(page).is_some_and(|shown| !shown.is_empty())
    });
    let shown = results_of(&page).unwrap();
    assert!(
        shown.contains(&("Barra".to_owned(), "Ilha › Galeria de Widgets".to_owned())),
        "{shown:?}"
    );
    // and Enter takes the keyboard to its list of bars (a list is named by the bar it shows)
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the keyboard on the list of bars", |page| {
        page.find("toggle button", "mesa")
            .is_some_and(|bars| bars.focused)
    });
}

/// A search that leads to a dimmed option leaves the keyboard on what unlocks it when the page
/// says what that is, and on the line itself when it does not.
#[test]
fn the_keyboard_stays_on_a_dimmed_line_it_was_led_to_or_on_what_unlocks_it() {
    let (mut koema_comp, mut painel, _, seen) = open_seen("busca-esmaecida", |runtime_dir| {
        let config = runtime_dir.join("config/koema");
        std::fs::write(config.join("appearance.toml"), "[motion]\nlevel = \"none\"\n").unwrap();
        // a Galeria that cannot be changed: the file has an error
        std::fs::write(config.join("island.toml"), "[[bar]\nname = \"desk\"\n").unwrap();
    });
    // the Animações page says where the level is: "Ir até lá" is where the keyboard stays
    koema_comp.search(&mut painel, &seen, "velocidade das animacoes");
    let page = koema_comp.until(
        &mut painel,
        &seen,
        "the keyboard on the way to the level",
        |page| {
            let line = page.holding("group", "Velocidade das animações");
            line.nodes()
                .iter()
                .any(|node| node.focused && node.name == "Ir até lá")
        },
    );
    assert!(
        page.find("slider", "Velocidade das animações")
            .is_some_and(|speed| !speed.sensitive)
    );
    // a Galeria that is all off says the way out above its lines: the keyboard goes there
    koema_comp.search(&mut painel, &seen, "pilha da janela");
    koema_comp.until(
        &mut painel,
        &seen,
        "the keyboard on the way out of the file's error",
        |page| {
            page.find("button", "Abrir o arquivo")
                .is_some_and(|open| open.focused)
        },
    );
}

/// How a text button the page puts at rest is seen: the colour
/// most of its pixels have, and the colour most of the page's pixels have in the strip left of it
/// (the page's own, which a flat button has too).
fn button_at_rest(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    screen: &mut camera::Screen,
    role: &str,
    name: &str,
) -> ([u8; 3], [u8; 3]) {
    let page = koema_comp.read(painel, seen);
    let width = koema_comp.outputs[0].current_mode().unwrap().size.w as usize;
    let rgba = screen.frame(&mut koema_comp.state, true);
    let (x, y, w, h) = seen.extents(page.find(role, name).unwrap_or_else(|| panic!("{}", page.dump())));
    let (left, top) = koema_comp.on_screen((48 + x, 47 + y));
    let (left, top) = (left as usize, top as usize);
    let commonest = |colours: Vec<[u8; 3]>| {
        *colours
            .iter()
            .max_by_key(|c| colours.iter().filter(|o| *o == *c).count())
            .unwrap()
    };
    let area = |from: usize, wide: usize| {
        commonest(
            (top..top + h as usize)
                .flat_map(|row| (from..from + wide).map(move |column| (column, row)))
                .map(|at| pixel_of(&rgba, width, at))
                .collect(),
        )
    };
    (area(left, w as usize), area(left - 6, 3))
}

/// A button with a text looks like a button at rest, as the others of the Painel do, and not like
/// the text beside it: its fill is not the page's, in both Temas (alto contraste draws an edge, which a
/// fill does not tell). The pointer is not on it.
fn assert_a_button_at_rest(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    config: &Path,
    seen: &Seen,
    place: &mut dyn FnMut(&mut KoemaComp, &mut Painel),
    role: &str,
    name: &str,
) {
    let output = koema_comp.outputs[0].clone();
    let mut screen = camera::Screen::new(&output);
    for look in [LOOKS[0], LOOKS[1]] {
        put_on(koema_comp, painel, config, look, "");
        place(koema_comp, painel);
        let (fill, page) = button_at_rest(koema_comp, painel, seen, &mut screen, role, name);
        eprintln!("{name}, {}: the fill {fill:?}, the page {page:?}", look.0);
        assert_ne!(
            fill, page,
            "{name} in {} is flat: it has the page's own colour",
            look.0
        );
    }
}

/// "Ver de novo", under the preview of the Animações page.
#[test]
fn ver_de_novo_looks_like_a_button_at_rest() {
    let (mut koema_comp, mut painel, config, seen) = open_with("bt-ver", (1280, 800), &[]);
    let mut place = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.search(painel, &seen, "nivel das animacoes");
        koema_comp.wait(painel, Duration::from_millis(1500));
    };
    assert_a_button_at_rest(
        &mut koema_comp,
        &mut painel,
        &config,
        &seen,
        &mut place,
        "button",
        "Ver de novo",
    );
}

/// "Esquecer", on each saved network of the Rede page.
#[test]
fn esquecer_of_a_network_looks_like_a_button_at_rest() {
    let aps = vec![private_nm::ap(b"Casa", 70, true)];
    let saved: [(&[u8], bool); 1] = [(b"Casa", true)];
    let (mut koema_comp, mut painel, config, seen, _fake) =
        open_network("bt-rede", Some(true), false, aps, &saved);
    let mut place = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.rede(painel, &seen);
        koema_comp.wait(painel, Duration::from_millis(1000));
    };
    assert_a_button_at_rest(
        &mut koema_comp,
        &mut painel,
        &config,
        &seen,
        &mut place,
        "button",
        "Esquecer Casa",
    );
}

/// "Esquecer", on each paired device of the Bluetooth page.
#[test]
fn esquecer_of_a_device_looks_like_a_button_at_rest() {
    let devices = vec![paired("Fones", "audio-headset", false, 1)];
    let (mut koema_comp, mut painel, config, seen, _fake) = open_bluetooth("bt-blue", Some("on"), devices);
    let mut place = |koema_comp: &mut KoemaComp, painel: &mut Painel| {
        koema_comp.bluetooth(painel, &seen);
        koema_comp.wait(painel, Duration::from_millis(1000));
    };
    assert_a_button_at_rest(
        &mut koema_comp,
        &mut painel,
        &config,
        &seen,
        &mut place,
        "button",
        "Esquecer Fones",
    );
}

/// The three places of a text button at rest ("Ver de novo", "Esquecer" of a network and of a
/// device) and the `lead` button, in Koema Escuro, Koema Claro and alto contraste. `KOEMA_PICTURE_SET` names the set
/// ("antes" or "depois").
#[test]
#[ignore]
fn pictures_of_the_text_buttons_at_rest() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let set = std::env::var("KOEMA_PICTURE_SET").unwrap_or_else(|_| "depois".into());
    for look in [LOOKS[0], LOOKS[1], LOOKS[3]] {
        let (mut koema_comp, mut painel, config, seen) = open_with("bt-fv", (1280, 800), &[]);
        put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.search(&mut painel, &seen, "nivel das animacoes");
        shoot_after(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("botoes-{set}-animacoes-{}", look.0),
            2000,
        );
        drop((painel, koema_comp));

        let aps = vec![private_nm::ap(b"Casa", 70, true)];
        let saved: [(&[u8], bool); 2] = [(b"Casa", true), (b"Longe", true)];
        let (mut koema_comp, mut painel, config, seen, _fake) =
            open_network("bt-fr", Some(true), false, aps, &saved);
        put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.rede(&mut painel, &seen);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("botoes-{set}-rede-{}", look.0),
        );
        drop((painel, koema_comp));

        let devices = vec![
            paired("Fones", "audio-headset", false, 1),
            paired("Teclado", "input-keyboard", false, 2),
        ];
        let (mut koema_comp, mut painel, config, seen, _fake) = open_bluetooth("bt-fb", Some("on"), devices);
        put_on(&mut koema_comp, &mut painel, &config, look, "");
        koema_comp.bluetooth(&mut painel, &seen);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("botoes-{set}-bluetooth-{}", look.0),
        );
    }
    // the button that leads to another page (`lead`) is as it is: how it looks at rest, on a line
    // that "Menos movimento" dims
    for look in [LOOKS[0], LOOKS[1]] {
        let (mut koema_comp, mut painel, config, seen) = open_with("bt-fl", (1280, 800), &[]);
        let dimmed = "[accessibility]\nreduce_motion = true\n";
        std::fs::write(config.join("appearance.toml"), format!("{}{dimmed}", look.1)).unwrap();
        std::fs::write(config.join("shell.toml"), look.2).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.search(&mut painel, &seen, "nivel das animacoes");
        shoot_after(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("botoes-{set}-lead-{}", look.0),
            2000,
        );
    }
}
