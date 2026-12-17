//! The switch of the Tiling and the layouts at the top of the Tiling page, against Koema Comp and the
//! real Painel: they show the Tiling of the Área de Trabalho in focus, change it at once, follow
//! what changes it by another way (a command of the canal de consultas, as the shortcut and the
//! Ilha's Widget send) and say why they do nothing outside Koema Comp.
use super::*;

const SWITCH: &str = "Tiling nesta Área de Trabalho";
/// What the switch's line says and the shortcut it names, one label.
fn about(keys: &str) -> String {
    format!("Arruma as janelas lado a lado, sozinho. {keys}")
}
/// The cards of the layouts, as the accessibility tree names their role.
const CARD: &str = "grid cell";

/// What Koema Comp answers `request` with, which must be an `ok`.
fn asked(koema_comp: &mut KoemaComp, request: &str) -> serde_json::Value {
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    assert!(reply["error"].is_null(), "{request}: {reply}");
    reply["ok"].clone()
}

/// The Área de Trabalho shown, as Koema Comp answers the query.
fn shown_area(koema_comp: &mut KoemaComp) -> serde_json::Value {
    let areas = asked(koema_comp, r#"{"query":"workspaces"}"#);
    let shown = areas
        .as_array()
        .unwrap()
        .iter()
        .find(|area| area["shown"] == true);
    shown.expect("an Área is shown").clone()
}

/// Runs Koema Comp until the Área shown is as `done` wants; that Área.
fn until_area(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    what: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let area = shown_area(koema_comp);
        if done(&area) {
            return area;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: not within {TIMEOUT:?}, the Área is {area}"
        );
        koema_comp.wait(painel, Duration::from_millis(50));
    }
}

/// The card named `name`, and whether it is the one marked.
fn card(page: &seen::Screen, name: &str) -> Option<bool> {
    page.find(CARD, name).map(|card| card.chosen)
}

/// Where the middle of `node` is on the monitor: the Painel's window with its title bar and its
/// border at the place the window mode gives it, the same the other pointer tests count on.
fn at_the_middle_of(koema_comp: &KoemaComp, seen: &Seen, node: &seen::Node) -> (f64, f64) {
    let (x, y, width, height) = seen.extents(node);
    koema_comp.on_screen((48 + x + width / 2, 47 + y + height / 2))
}

/// The switch turns the Tiling of the Área in focus at once, and a card chooses its layout; what
/// Koema Comp's own commands do, and going to another Área, are seen; the line about the shortcut
/// follows the file.
#[test]
fn the_tiling_page_switch_turns_the_tiling_of_the_area_in_focus_and_its_cards_choose_the_layout() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("tiling-chave", |_| {});
    koema_comp.go(&mut painel, &seen, "layout padrao");
    let page = koema_comp.until(&mut painel, &seen, "the switch and the seven cards", |page| {
        page.find("switch", SWITCH).is_some() && page.names(CARD).len() == 7
    });
    // off, the Área floats; the layout that it gets is the default, BSP, marked
    assert_eq!(shown_area(&mut koema_comp)["mode"], "floating");
    let switch = page.find("switch", SWITCH).unwrap();
    assert!(!switch.chosen && switch.sensitive, "{}", page.dump());
    assert!(
        page.says(&about("Também liga e desliga com Alt+T.")),
        "{}",
        page.dump()
    );
    assert_eq!(card(&page, "BSP"), Some(true), "{}", page.dump());

    // the shortcut, pressed as a person does, turns the Tiling on in Koema Comp and the switch follows
    koema_comp.chord(&mut painel, &[ALT, T]);
    let area = until_area(&mut koema_comp, &mut painel, "the Tiling on", |area| {
        area["mode"] == "tiling"
    });
    assert_eq!(area["layout"], "bsp");
    koema_comp.until(&mut painel, &seen, "the switch on", |page| {
        page.find("switch", SWITCH).is_some_and(|switch| switch.chosen)
    });

    // a card chosen from the keyboard: back from the default layout's list to the cards, the
    // arrow, Enter
    koema_comp.tab_until(&mut painel, &seen, &[SHIFT, TAB], CARD, "BSP");
    koema_comp.tab_until(&mut painel, &seen, &[RIGHT], CARD, "Colunas");
    koema_comp.type_key(&mut painel, ENTER);
    let area = until_area(&mut koema_comp, &mut painel, "Colunas in force", |area| {
        area["layout"] == "columns"
    });
    assert_eq!(area["mode"], "tiling");
    koema_comp.until(&mut painel, &seen, "Colunas marked", |page| {
        card(page, "Colunas") == Some(true)
    });

    // what Koema Comp's commands do, with the page open: the layout, then the Tiling off
    asked(&mut koema_comp, r#"{"command":"next-tiling-layout"}"#);
    koema_comp.until(&mut painel, &seen, "Linhas marked", |page| {
        card(page, "Linhas") == Some(true)
    });
    asked(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    koema_comp.until(&mut painel, &seen, "the switch off", |page| {
        page.find("switch", SWITCH).is_some_and(|switch| !switch.chosen)
    });
    // the layout is kept while the Área floats, and the card still says which
    assert_eq!(shown_area(&mut koema_comp)["layout"], "rows");
    assert_eq!(card(&koema_comp.read(&mut painel, &seen), "Linhas"), Some(true));
    // the switch turned off by a click ends the Tiling again
    asked(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    koema_comp.until(&mut painel, &seen, "the switch on again", |page| {
        page.find("switch", SWITCH).is_some_and(|switch| switch.chosen)
    });
    // the pointer on the switch turns it off, in Koema Comp
    let page = koema_comp.read(&mut painel, &seen);
    let at = at_the_middle_of(&koema_comp, &seen, page.find("switch", SWITCH).unwrap());
    koema_comp.click_at(&mut painel, at);
    until_area(
        &mut koema_comp,
        &mut painel,
        "the Tiling off by the switch",
        |area| area["mode"] == "floating",
    );
    koema_comp.until(&mut painel, &seen, "the switch off by the pointer", |page| {
        page.find("switch", SWITCH).is_some_and(|switch| !switch.chosen)
    });
    // the pointer on a card, with the Área floating, keeps the layout for when it turns on
    let page = koema_comp.read(&mut painel, &seen);
    let at = at_the_middle_of(&koema_comp, &seen, page.find(CARD, "Grade").unwrap());
    koema_comp.click_at(&mut painel, at);
    let area = until_area(&mut koema_comp, &mut painel, "Grade kept", |area| {
        area["layout"] == "grid"
    });
    assert_eq!(area["mode"], "floating");
    koema_comp.until(&mut painel, &seen, "Grade marked", |page| {
        card(page, "Grade") == Some(true) && card(page, "Linhas") == Some(false)
    });

    // another Área has a Tiling of its own, off, with the default layout; the first keeps its own
    asked(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    koema_comp.until(&mut painel, &seen, "the second Área: off, BSP", |page| {
        page.find("switch", SWITCH).is_some_and(|switch| !switch.chosen) && card(page, "BSP") == Some(true)
    });
    asked(&mut koema_comp, r#"{"command":"previous-workspace"}"#);
    koema_comp.until(&mut painel, &seen, "the first Área again: Grade", |page| {
        card(page, "Grade") == Some(true)
    });

    // the shortcut the line names is the file's, read again when it is saved
    save(
        &config.join("koema-comp.toml"),
        "[shortcuts]\ntoggle_tiling = \"Mod+Y\"\n",
    );
    koema_comp.until(&mut painel, &seen, "the new shortcut", |page| {
        page.says(&about("Também liga e desliga com Alt+Y."))
    });
    save(
        &config.join("koema-comp.toml"),
        "[shortcuts]\ntoggle_tiling = \"\"\n",
    );
    koema_comp.until(&mut painel, &seen, "no shortcut", |page| {
        page.says(&about(
            "O atalho do Tiling não está definido: ele liga e desliga só por aqui.",
        ))
    });
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// Outside Koema Comp nothing can be turned or chosen: the two lines are dimmed, with why, and the
/// switch asks nothing of anyone.
#[test]
fn outside_koema_comp_the_switch_and_the_cards_are_dimmed_with_the_reason() {
    let seen = Seen::start("tiling-chave-fora");
    let (mut koema_comp, mut painel, config, _) = open_where("tiling-chave-fora", false, Some(&seen), |_| {});
    koema_comp.go(&mut painel, &seen, "layout padrao");
    let why = "Fora do Koema Comp o Painel de Configurações não liga o Tiling nem escolhe o layout: \
               abra-o na sessão do KoemaOS.";
    let page = koema_comp.until(&mut painel, &seen, "the reason", |page| page.says(why));
    let switch = page.find("switch", SWITCH).expect("the switch is there");
    assert!(!switch.sensitive && !switch.chosen, "{}", page.dump());
    assert!(!page.find("list", "Layout").unwrap().sensitive, "{}", page.dump());
    assert!(
        !page.says(&about("Também liga e desliga com Mod+T.")),
        "{}",
        page.dump()
    );
    // the default layout, for the Áreas new, is still there to be chosen
    assert!(page.says("Layout padrão"), "{}", page.dump());
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// What the cards show of their selection while the keyboard goes over them: the one marked is the
/// layout the Área has, and only Enter changes it.
#[test]
fn the_arrows_move_over_the_cards_without_changing_the_layout_or_its_mark() {
    let (mut koema_comp, mut painel, config, seen) = open_seen("tiling-setas", |_| {});
    koema_comp.go(&mut painel, &seen, "layout padrao");
    koema_comp.until(&mut painel, &seen, "the cards", |page| {
        page.names(CARD).len() == 7
    });
    asked(&mut koema_comp, r#"{"command":"set-tiling","on":true}"#);
    koema_comp.until(&mut painel, &seen, "the switch on", |page| {
        page.find("switch", SWITCH).is_some_and(|switch| switch.chosen)
    });
    koema_comp.tab_until(&mut painel, &seen, &[SHIFT, TAB], CARD, "BSP");
    koema_comp.tab_until(&mut painel, &seen, &[RIGHT], CARD, "Colunas");
    // the keyboard is on Colunas; the Área still has BSP, and BSP is still the one marked
    let page = koema_comp.read(&mut painel, &seen);
    assert_eq!(shown_area(&mut koema_comp)["layout"], "bsp");
    assert_eq!(card(&page, "BSP"), Some(true), "{}", page.dump());
    assert_eq!(card(&page, "Colunas"), Some(false), "{}", page.dump());
    // leaving the cards with Tab changes nothing either
    koema_comp.type_key(&mut painel, TAB);
    let page = koema_comp.until(&mut painel, &seen, "the keyboard out of the cards", |page| {
        !page.find(CARD, "Colunas").is_some_and(|card| card.focused)
    });
    assert_eq!(shown_area(&mut koema_comp)["layout"], "bsp");
    assert_eq!(card(&page, "BSP"), Some(true), "{}", page.dump());
    assert_eq!(painel.ended, None);
    log_clean(&config);
}

/// The sidebar's row chosen, by name.
fn chosen_row(page: &seen::Screen) -> Option<String> {
    let rows = page.nodes().iter();
    rows.filter(|node| node.role == "list item" && node.chosen)
        .map(|node| node.name.clone())
        .next()
}

/// The Tiling page from its start, as a person gets there from the sidebar with the arrows: the
/// row of another page, then its own, so that the page is made again and shows its top. The search
/// takes the keyboard to a control and the page scrolls to it, which cuts the head of the page in
/// a picture.
fn open_the_page(koema_comp: &mut KoemaComp, painel: &mut Painel, seen: &Seen) {
    let page = koema_comp.read(painel, seen);
    let here = chosen_row(&page).expect("a page chosen");
    // the keyboard back on the chosen row of the sidebar, wherever it was
    koema_comp.tab_until(painel, seen, &[SHIFT, TAB], "list item", &here);
    for target in ["Atalhos", "Tiling"] {
        for _ in 0..40 {
            let page = koema_comp.read(painel, seen);
            let rows = page.names("list item");
            let now = chosen_row(&page).expect("a page chosen");
            if now == target {
                break;
            }
            let (from, to) = (
                rows.iter().position(|row| *row == now),
                rows.iter().position(|row| *row == target),
            );
            koema_comp.type_key(painel, if to > from { DOWN } else { UP });
            koema_comp.until(painel, seen, "the next page", |page| {
                chosen_row(page).as_deref() != Some(&now)
            });
        }
    }
    koema_comp.until(painel, seen, "the Tiling page", |page| {
        page.find("switch", SWITCH).is_some() && page.names(CARD).len() == 7
    });
}

/// Not compared: pictures of the switch and the layout cards on the Tiling page, in the Painel's
/// dark and light looks, with the Tiling off and on, with the keyboard on a card, with the text
/// 1.5 times larger and in alto contraste, in a narrow window, and outside Koema Comp. Run with the
/// folder for the PNGs in `KOEMA_PICTURES`.
#[test]
#[ignore]
fn pictures_of_the_tiling_switch_and_layout_cards() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_seen("fotos-tiling-chave", |_| {});
    asked(&mut koema_comp, r#"{"command":"set-tiling","on":false}"#);
    for (scheme, tema) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        // claro ou escuro is the Tema's alone
        save(&config.join("shell.toml"), &format!("theme = \"{tema}\"\n"));
        for (scene, extra) in [
            ("padrao", ""),
            ("texto-grande", "\n[accessibility]\ntext_scale = 1.5\n"),
            ("alto-contraste", "\n[accessibility]\nhigh_contrast = true\n"),
        ] {
            std::fs::write(config.join("appearance.toml"), extra).unwrap();
            asked(&mut koema_comp, r#"{"command":"set-tiling","on":false}"#);
            open_the_page(&mut koema_comp, &mut painel, &seen);
            koema_comp.until(&mut painel, &seen, "the switch off", |page| {
                page.find("switch", SWITCH).is_some_and(|switch| !switch.chosen)
            });
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            let output = koema_comp.outputs[0].clone();
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("tiling-pagina-{scene}-{scheme}-desligado"),
            );
            asked(&mut koema_comp, r#"{"command":"set-tiling","on":true}"#);
            asked(
                &mut koema_comp,
                r#"{"command":"set-tiling-layout","layout":"columns"}"#,
            );
            koema_comp.until(&mut painel, &seen, "on, Colunas", |page| {
                page.find("switch", SWITCH).is_some_and(|switch| switch.chosen)
                    && card(page, "Colunas") == Some(true)
            });
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("tiling-pagina-{scene}-{scheme}-ligado"),
            );
            if scene == "padrao" {
                // the keyboard on a card that is not the one marked
                koema_comp.tab_until(&mut painel, &seen, &[TAB], CARD, "BSP");
                koema_comp.tab_until(&mut painel, &seen, &[RIGHT], CARD, "Linhas");
                koema_comp.wait(&mut painel, Duration::from_secs(1));
                camera.take(
                    &mut koema_comp.state,
                    &output,
                    &format!("tiling-pagina-teclado-{scheme}"),
                );
            }
        }
    }
    // a narrow window, the Tiling on
    std::fs::write(config.join("appearance.toml"), "").unwrap();
    save(&config.join("shell.toml"), "theme = \"Koema Escuro\"\n");
    koema_comp.narrow(&mut painel);
    koema_comp.go(&mut painel, &seen, "layout padrao");
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, "tiling-pagina-estreita-ligado");
}

/// Not compared: the same page outside Koema Comp, its two lines dimmed with the reason.
#[test]
#[ignore]
fn pictures_of_the_tiling_switch_outside_koema_comp() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let seen = Seen::start("fotos-tiling-chave-fora");
    let (mut koema_comp, mut painel, config, _) =
        open_where("fotos-tiling-chave-fora", false, Some(&seen), |_| {});
    for (scheme, tema) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        save(&config.join("shell.toml"), &format!("theme = \"{tema}\"\n"));
        open_the_page(&mut koema_comp, &mut painel, &seen);
        koema_comp.until(&mut painel, &seen, "the reason", |page| {
            page.says(
                "Fora do Koema Comp o Painel de Configurações não liga o Tiling nem escolhe o layout: \
                 abra-o na sessão do KoemaOS.",
            )
        });
        koema_comp.wait(&mut painel, Duration::from_secs(1));
        let output = koema_comp.outputs[0].clone();
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("tiling-pagina-fora-do-koema-comp-{scheme}"),
        );
    }
}
