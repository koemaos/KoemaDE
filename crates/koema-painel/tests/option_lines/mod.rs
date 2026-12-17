//! Where what a line of a page has at its end stops: at one distance from the line's own edge on every kind
//! of control, on every page, whatever else the line has (a reset button, a number, a second
//! button), so that the controls of a page end on one vertical line.
use super::*;

/// How far from the line's edge its controls end, as the accessibility tree measures it: the line's
/// padding of 16 px and 16 px more, which the tree leaves out of the extents of the widgets above
/// (the card's border and the page's padding); the pictures measure 16 from the card's border. A
/// reserved room at the end of a line, as the reset button had, makes it more; a line with
/// nothing at its end, less.
const EDGE: i32 = 32;
/// The lines whose control is a group of choices.
const SEGMENTED: [&str; 2] = ["Luz noturna", "Alinhamento"];

/// The right edge of the line `line`'s controls, and of the line itself: what in the line is no
/// text of it (the labels, but a number beside a slider) and no reset button nor way to what
/// unlocks it.
fn edges(page: &seen::Screen, seen: &Seen, line: &str) -> (i32, i32) {
    let holder = page
        .holder("group", line)
        .unwrap_or_else(|| panic!("the line {line:?}"));
    let (x, _, width, _) = seen.extents(holder);
    let edge = x + width;
    let inside = page.holding("group", line);
    let controls = inside.nodes().iter().skip(1).filter(|node| {
        let (_, _, width, _) = seen.extents(node);
        width > 0
            && match node.role.as_str() {
                "label" => node.name.parse::<f64>().is_ok(),
                "switch" | "slider" | "combo box" | "toggle button" | "button" | "spin button" => {
                    !node.name.starts_with("Voltar ao padrão") && node.name != "Ir até lá"
                }
                _ => false,
            }
    });
    let end = controls
        .map(|node| {
            let (x, _, width, _) = seen.extents(node);
            x + width
        })
        .max()
        .unwrap_or_else(|| panic!("a control in the line {line:?}\n{}", inside.dump()));
    (end, edge)
}

/// A page, shown by the search, with each of its `lines` read.
fn page_edges(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    search: &str,
    lines: &[&str],
) -> Vec<(String, i32)> {
    koema_comp.search(painel, seen, search);
    let page = koema_comp.until(painel, seen, search, |page| {
        lines.iter().all(|line| page.holder("group", line).is_some())
    });
    lines
        .iter()
        .map(|line| {
            let (control, edge) = edges(&page, seen, line);
            ((*line).to_owned(), edge - control)
        })
        .collect()
}

/// The controls of every kind of line, on several pages, end at one distance from the edge of their lines: a
/// switch, a list, a slider with its number, a colour, a group of choices, a recorder with the
/// button beside it, the Tiling's own lines; with the reset button lit or not.
#[test]
fn what_a_line_has_at_its_end_stops_at_one_distance_from_its_edge_on_every_page() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("fim-das-linhas", |_| {});
    // a line changed, which has its reset button lit
    std::fs::write(config.join("koema-comp.toml"), "[frame]\ncorner_radius = 3\n").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    let pages: [(&str, &[&str]); 8] = [
        ("janelas e areas", &["Cantos das janelas", "Sombra das janelas"]),
        ("aparencia", &["Como a imagem ocupa a tela", "Cor do fundo"]),
        ("luz noturna", &["Luz noturna", "Ligar às"]),
        ("atalhos", &["Abrir o terminal"]),
        (
            "tiling",
            &["Tiling nesta Área de Trabalho", "Espaço entre as janelas"],
        ),
        ("teclado", &["Atraso da repetição"]),
        ("animacoes", &["Velocidade das animações"]),
        (
            "barra de tarefas",
            &["Relógio", "Alinhamento", "Alternador de Áreas de Trabalho"],
        ),
    ];
    let mut wrong = Vec::new();
    for (search, lines) in pages {
        for (line, gap) in page_edges(&mut koema_comp, &mut painel, &seen, search, lines) {
            // a group of choices has a track 4 px wider than its last button
            let inset = if SEGMENTED.contains(&line.as_str()) { 4 } else { 0 };
            if (gap - EDGE - inset).abs() > 1 {
                wrong.push(format!("{search}: {line:?} ends {gap} px from its edge"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A page chosen by the search has the keyboard on its first control, not on the reset button of
/// the first option, which is lit when that option is changed and comes before its control; and not
/// on the line, which has the keyboard only when it has nothing else to give it to.
#[test]
fn a_page_found_by_its_name_has_the_keyboard_on_its_first_control_not_on_a_reset_button() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("primeiro-controle", |_| {});
    std::fs::write(config.join("koema-comp.toml"), "[frame]\ncorner_radius = 3\n").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    koema_comp.search(&mut painel, &seen, "janelas e areas");
    let page = koema_comp.until(&mut painel, &seen, "the first control", |page| {
        page.find("slider", "Cantos das janelas")
            .is_some_and(|slider| slider.focused)
    });
    let reset = page
        .find("button", "Voltar ao padrão: Cantos das janelas")
        .unwrap();
    assert!(
        reset.sensitive && !reset.focused,
        "the reset is lit and has no keyboard"
    );
}

/// A device whose name is long, as a server writes a card and its port, is cut in its list and does
/// not make the Som page, and with it the window, wider than the sidebar of icons and the page can
/// be in 700 px: the window is as narrow as the monitor, which it could not be at 894 px.
#[test]
fn a_long_device_name_does_not_keep_the_som_page_from_a_narrow_window() {
    let long = "a|Alto-falantes internos do computador (analógico estéreo, saída principal do cartão de som)";
    let Some((mut koema_comp, mut painel, seen, _sound, _)) =
        open_sound("som-nome-longo", &[long, "b"], &["mic"])
    else {
        return;
    };
    koema_comp.som(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the devices", |page| {
        page.all("combo box").len() == 1
    });
    koema_comp.narrow(&mut painel);
    let page = koema_comp.read(&mut painel, &seen);
    let list = page.all("combo box")[0];
    let (x, _, width, _) = seen.extents(list);
    assert!(
        x >= 0 && x + width <= 700,
        "the list at {x} for {width} px, in a window of 700"
    );
}
