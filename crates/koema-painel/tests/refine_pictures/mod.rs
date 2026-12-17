//! Pictures of the refining of the Ilha page's Galeria (the Tiling's line), of its bars' group and of
//! the search (the fill of the highlight of the line found, a result found by its description),
//! `#[ignore]`d and not compared: in both Temas, with the text at 1.5 and in alto contraste, on the
//! window the Painel opens with on a monitor of 1920 x 1080. Run with the folder for the PNGs in
//! `KOEMA_PICTURES`; each window's place is printed, for the crop. The same tests make the pictures of
//! before and after.

use super::*;

/// The monitor of the pictures.
const SIZE: (i32, i32) = (1920, 1080);

/// A Painel on the Ilha page's file of `island`, with the three sample apps.
fn open_on(name: &str, island: &str) -> (KoemaComp, Painel, PathBuf, Seen) {
    open_sized(name, SIZE, |runtime_dir| {
        polish_pictures::sample_apps(runtime_dir);
        std::fs::write(runtime_dir.join("config/koema/island.toml"), island).unwrap();
    })
}

/// Puts the look `look` of [`LOOKS`] in the folder of configuration and waits for the Painel to
/// follow it.
fn look_on(koema_comp: &mut KoemaComp, painel: &mut Painel, config: &Path, look: (&str, &str, &str)) {
    std::fs::write(config.join("appearance.toml"), look.1).unwrap();
    std::fs::write(config.join("shell.toml"), look.2).unwrap();
    koema_comp.wait(painel, Duration::from_secs(2));
}

/// The pointer off the page, so that no line is lit by it.
fn pointer_away(koema_comp: &mut KoemaComp, painel: &mut Painel) {
    let width = koema_comp
        .state
        .space
        .elements()
        .next()
        .unwrap()
        .geometry()
        .size
        .w;
    let away = koema_comp.on_screen((width - 100, 75));
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(away.into(), time);
    koema_comp.wait(painel, Duration::from_millis(300));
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
fn pixel(rgba: &[u8], width: usize, (x, y): (usize, usize)) -> [u8; 3] {
    let at = (y * width + x) * 4;
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

/// The Galeria's line of the Tiling wears the outline of a window, as the Widget of the Tiling does in
/// the Ilha while it is off, in the place of an icon of the theme: read off the pixels, what is drawn
/// in the place of its icon is a square of about 14 px that is empty inside (a grid of dots has a dot
/// in the middle).
#[test]
fn the_galerias_tiling_line_wears_the_outline_of_a_window() {
    let (mut koema_comp, mut painel, _, seen) = open_on("fr-contorno", ILHA_PADRAO);
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    let mut screen = camera::Screen::new(&output);
    koema_comp.go(&mut painel, &seen, "liga o tiling e escolhe");
    // the highlight of the search is over
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    let page = koema_comp.read(&mut painel, &seen);
    let (x, y, _, h) = seen.extents(page.holder("group", "Tiling").unwrap());
    let (left, middle) = koema_comp.on_screen((32 + x, 32 + y + h / 2));
    let (left, middle) = (left as usize, middle as usize);
    let rgba = screen.frame(&mut koema_comp.state, true);
    let card = pixel(&rgba, width, (left + 8, middle));
    // the ink of what is in the place of the icon: what is 3 to 1 or more against the card, from
    // the line's padding to the room of the icon and its 16 px of gap
    let ink = |at: (usize, usize)| contrast(card, pixel(&rgba, width, at)) >= 3.0;
    let inked: Vec<(usize, usize)> = (left + 10..left + 48)
        .flat_map(|column| (middle - 16..middle + 16).map(move |row| (column, row)))
        .filter(|&at| ink(at))
        .collect();
    assert!(!inked.is_empty(), "an icon at the left of the line");
    let (first, last) = (
        inked.iter().map(|at| at.0).min().unwrap(),
        inked.iter().map(|at| at.0).max().unwrap(),
    );
    let (top, bottom) = (
        inked.iter().map(|at| at.1).min().unwrap(),
        inked.iter().map(|at| at.1).max().unwrap(),
    );
    let (wide, high) = (last - first + 1, bottom - top + 1);
    assert!(
        (13..=17).contains(&wide) && (13..=17).contains(&high),
        "a window's outline, {wide} x {high} px at {first}, {top}"
    );
    // empty inside, whole at its four edges
    assert!(
        !ink((first + wide / 2, top + high / 2)),
        "something in the middle of the outline"
    );
    for at in [
        (first + wide / 2, top),
        (first + wide / 2, bottom),
        (first, top + high / 2),
        (last, top + high / 2),
    ] {
        assert!(ink(at), "the outline is cut at {at:?}");
    }
}

/// The bars' group of the Ilha page is made of the lines of the rule: the option's own line (the one
/// that goes back to the default, with the field of a new bar) and, for each bar, a line of its name
/// (with the button that takes it out), of its width and of its monitors, each named by its bar so
/// that the search tells two bars apart. Every control is in the line of what it changes.
#[test]
fn the_bars_group_of_the_ilha_page_is_the_lines_of_the_rule_for_each_bar() {
    let (mut koema_comp, mut painel, _, seen) = open_on("fr-linhas", DUAS_BARRAS);
    koema_comp.go(&mut painel, &seen, "barras da ilha");
    let page = koema_comp.read(&mut painel, &seen);
    let group = "Barras, largura e monitores";
    let lines: Vec<String> = (page.page_lines().into_iter())
        .filter(|(_, section, _)| section == group)
        .map(|(_, _, line)| line)
        .collect();
    assert_eq!(
        lines,
        [
            "Barras da Ilha",
            "Barra “mesa”",
            "Largura da barra “mesa”",
            "Monitores da barra “mesa”",
            "Barra “portatil”",
            "Largura da barra “portatil”",
            "Monitores da barra “portatil”",
        ]
    );
    // what each line holds: the controls of what it changes, and nothing else
    let holds = |line: &str, role: &str, name: &str| page.holding("group", line).find(role, name).is_some();
    for (line, role, name) in [
        ("Barras da Ilha", "text box", "Nome da nova barra"),
        ("Barras da Ilha", "button", "Acrescentar a barra"),
        ("Barras da Ilha", "button", "Voltar ao padrão: Barras da Ilha"),
        ("Barra “mesa”", "text box", "Nome da barra"),
        ("Barra “mesa”", "button", "Tirar a barra"),
        ("Largura da barra “mesa”", "toggle button", "Pelo conteúdo"),
        ("Largura da barra “mesa”", "toggle button", "Inteira"),
        ("Monitores da barra “mesa”", "checkbox", "Todos os monitores"),
        ("Monitores da barra “mesa”", "checkbox", "Koema Headless"),
        ("Barra “portatil”", "text box", "Nome da barra"),
        ("Largura da barra “portatil”", "toggle button", "Inteira"),
        ("Monitores da barra “portatil”", "checkbox", "Todos os monitores"),
    ] {
        assert!(
            holds(line, role, name),
            "{line}: no {role} {name:?} in:\n{}",
            page.dump()
        );
    }
    // and the search finds the line of one bar and not of the other
    let page = typed_search(&mut koema_comp, &mut painel, &seen, "largura da barra portatil");
    let shown = results_of(&page).unwrap();
    let place = "Ilha › Barras, largura e monitores".to_owned();
    assert!(
        shown.contains(&("Largura da barra “portatil”".to_owned(), place.clone())),
        "{shown:?}"
    );
    assert!(
        !shown.contains(&("Largura da barra “mesa”".to_owned(), place)),
        "{shown:?}"
    );
}

/// The results of a search come grouped by page, with the name of the page over each group of the
/// results of its lines (a page found by its name is a result of its own, before the groups); the
/// keyboard walks the results with the arrows and never stops on a name of a page; and a result is
/// still read with its page, as it always was.
#[test]
fn the_results_of_a_search_are_grouped_by_page_with_its_name_over_each_group() {
    let (mut koema_comp, mut painel, _, seen) = open_on("fr-grupos", ILHA_PADRAO);
    let page = typed_search(&mut koema_comp, &mut painel, &seen, "monitor");
    let items = results_and_headers(&page).unwrap();
    let sidebar: Vec<&str> = page.names("list item");
    // the page of a line: the first part of the place it says
    let page_of = |place: &str| place.split(" › ").next().unwrap().to_owned();
    let is_page = |name: &str, place: &str| !place.contains('›') && sidebar.contains(&name);
    let mut expected = Vec::new();
    let mut last: Option<String> = None;
    for item in &items {
        let Shown::Result(name, place, _) = item else {
            continue;
        };
        if is_page(name, place) {
            continue;
        }
        let of = page_of(place);
        if last.as_ref() != Some(&of) {
            expected.push(of.clone());
            last = Some(of);
        }
    }
    assert!(
        expected.len() >= 3,
        "lines on three pages or more: {expected:?} in {items:?}"
    );
    let results: Vec<(String, String, Option<String>)> = results_with_parts(&page).unwrap();
    let read = |(name, place, part): &(String, String, Option<String>)| match part {
        Some(part) => format!("{name}, {place}, {part}"),
        None => format!("{name}, {place}"),
    };
    // each group has its page's name once and nothing else is a header (the tree lists the names
    // after the rows: where they are is read from their places)
    let headers = (items.iter())
        .filter(|item| matches!(item, Shown::Header(_)))
        .count();
    assert_eq!(headers, expected.len(), "{items:?}");
    let rows: Vec<(String, (i32, i32))> = (results.iter())
        .map(|result| {
            let said = read(result);
            let row = page
                .find("list item", &said)
                .unwrap_or_else(|| panic!("{said:?}"));
            let (_, y, _, height) = seen.extents(row);
            (said, (y, y + height))
        })
        .collect();
    // a header is a label of a page's name that no row holds, and the group a result is in is the
    // one of the nearest header above it
    let mut at: Vec<(i32, String)> = (page.all("label").into_iter())
        // not the sidebar's (264 px wide), which names the pages too
        .filter(|label| expected.contains(&label.name) && seen.extents(label).0 > 300)
        .map(|label| (seen.extents(label).1, label.name.clone()))
        .filter(|(y, _)| !rows.iter().any(|(_, (top, bottom))| (*top..*bottom).contains(y)))
        .collect();
    at.sort();
    assert_eq!(
        at.iter().map(|(_, name)| name).collect::<Vec<_>>(),
        expected.iter().collect::<Vec<_>>(),
        "{items:?}"
    );
    for (result, (said, (top, _))) in results.iter().zip(&rows) {
        let above = at.iter().rev().find(|(y, _)| y <= top).map(|(_, name)| name);
        let (name, place, _) = result;
        match is_page(name, place) {
            true => assert_eq!(above, None, "a page found comes before the groups: {said}"),
            false => assert_eq!(above, Some(&page_of(place)), "{said}"),
        }
    }

    // the arrows go over the results, one by one, across the groups, and never stop on a header
    let on = |page: &seen::Screen| {
        (page.all("list item").into_iter())
            .find(|row| row.focused)
            .map(|row| row.name.clone())
    };
    for result in &results {
        koema_comp.type_key(&mut painel, DOWN);
        let said = read(result);
        koema_comp.until(&mut painel, &seen, &said, |page| {
            on(page).as_deref() == Some(said.as_str())
        });
    }
}

/// The Galeria's line of the Tiling, led to by the search for what it says it does: at rest.
#[test]
#[ignore]
fn pictures_of_the_tiling_line_of_the_galeria() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-tiling", ILHA_PADRAO);
    for look in LOOKS {
        look_on(&mut koema_comp, &mut painel, &config, look);
        koema_comp.go(&mut painel, &seen, "liga o tiling e escolhe");
        pointer_away(&mut koema_comp, &mut painel);
        shoot_after(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("galeria-tiling-{}", look.0),
            1800,
        );
    }
}

/// The Ilha page's last group, with one bar and with two: at rest, the page at its end.
#[test]
#[ignore]
fn pictures_of_the_bars_group_of_the_ilha_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-barras", ILHA_PADRAO);
    for (bars, island) in [("uma", ILHA_PADRAO), ("duas", DUAS_BARRAS)] {
        std::fs::write(config.join("island.toml"), island).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        for look in LOOKS {
            look_on(&mut koema_comp, &mut painel, &config, look);
            koema_comp.go(&mut painel, &seen, "barras da ilha");
            koema_comp.scroll_by(&mut painel, 60);
            pointer_away(&mut koema_comp, &mut painel);
            shoot_after(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("barras-{bars}-{}", look.0),
                800,
            );
        }
    }
}

/// What the accessibility tree says of the bars' group, with one bar and with two: every named
/// thing from the group's title to the end of the page, to list the options before and after.
#[test]
#[ignore]
fn a_list_of_what_the_bars_group_has() {
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-arvore", ILHA_PADRAO);
    for (bars, island) in [("uma", ILHA_PADRAO), ("duas", DUAS_BARRAS)] {
        std::fs::write(config.join("island.toml"), island).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.go(&mut painel, &seen, "barras da ilha");
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        let dump = koema_comp.read(&mut painel, &seen).dump();
        let from = dump
            .find("Barras, largura e monitores")
            .expect("the group's title");
        eprintln!("== {bars} bar(s)\n{}", &dump[from..]);
    }
}

/// The highlight of the line the search led to, held still ("Menos movimento" lights the line with
/// the blink's highest point and keeps it for a while), and at rest: the line of the Timer in the
/// Galeria, one with a note beside its name, and one that is dimmed with the way to what unlocks it.
#[test]
#[ignore]
fn pictures_of_the_highlight_of_the_line_found() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-pisca", ILHA_PADRAO);
    for look in LOOKS {
        // the look's own file, with "Menos movimento" in its table of accessibility
        let still = match look.1.is_empty() {
            true => "[accessibility]\nreduce_motion = true\n".to_owned(),
            false => format!("{}reduce_motion = true\n", look.1),
        };
        let lines = [
            ("galeria", "timer e cronometro", ""),
            ("nota", "contagem de notificacoes", ""),
            // the keyboard on the line itself: its ring and the highlight on the same edge
            ("anel", "mouse para canhotos", ""),
            (
                "esmaecida",
                "velocidade das animacoes",
                "[motion]\nlevel = \"none\"\n",
            ),
        ];
        for (what, text, more) in lines {
            std::fs::write(config.join("appearance.toml"), format!("{still}{more}")).unwrap();
            std::fs::write(config.join("shell.toml"), look.2).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            typed_search(&mut koema_comp, &mut painel, &seen, text);
            koema_comp.type_key(&mut painel, ENTER);
            let name = |when: &str| format!("destaque-{what}-{}-{when}", look.0);
            shoot_after(&mut koema_comp, &mut painel, &mut camera, &name("aceso"), 700);
            shoot_after(&mut koema_comp, &mut painel, &mut camera, &name("repouso"), 2500);
        }
    }
}

/// The results of searches that are on lines of three pages or more, grouped by page: in the four
/// looks on the usual window and in a window so narrow that the sidebar folds to its icons.
#[test]
#[ignore]
fn pictures_of_the_results_grouped_by_page() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-grupos-pic", ILHA_PADRAO);
    for look in LOOKS {
        look_on(&mut koema_comp, &mut painel, &config, look);
        for (what, text) in [("monitor", "monitor"), ("rede", "rede")] {
            typed_search(&mut koema_comp, &mut painel, &seen, text);
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("grupos-{what}-{}", look.0),
            );
        }
    }
    // the keyboard on a result under the second header, in the look the first of the list
    look_on(&mut koema_comp, &mut painel, &config, LOOKS[0]);
    typed_search(&mut koema_comp, &mut painel, &seen, "monitor");
    for _ in 0..5 {
        koema_comp.type_key(&mut painel, DOWN);
    }
    shoot(&mut koema_comp, &mut painel, &mut camera, "grupos-teclado-escuro");
    drop(painel);
    // the narrow window: maximised on a monitor 700 px wide, where the sidebar is of icons only
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-grupos-est", ILHA_PADRAO);
    koema_comp.narrow(&mut painel);
    for look in [LOOKS[0], LOOKS[2]] {
        look_on(&mut koema_comp, &mut painel, &config, look);
        typed_search(&mut koema_comp, &mut painel, &seen, "monitor");
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("grupos-estreita-{}", look.0),
        );
    }
}

/// The results of searches whose words are in names and in descriptions: some found by the name,
/// some by the description alone.
#[test]
#[ignore]
fn pictures_of_the_results_found_by_their_description() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_on("fr-descricao", ILHA_PADRAO);
    for look in LOOKS {
        look_on(&mut koema_comp, &mut painel, &config, look);
        for (what, text) in [("varios", "cor"), ("grafico", "grafico"), ("um", "download")] {
            typed_search(&mut koema_comp, &mut painel, &seen, text);
            shoot(
                &mut koema_comp,
                &mut painel,
                &mut camera,
                &format!("descricao-{what}-{}", look.0),
            );
        }
    }
}
