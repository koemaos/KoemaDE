//! The Acessibilidade page: `appearance.toml`'s `[accessibility]` goes in, the four cards come
//! out; and the Animações page says it is off because of it.

use koema_config::{appearance::Appearance, toml_edit::value};
use koema_painel::{Control, Lead, acessibilidade, animations, change, search};

use super::config_dir;

#[test]
fn without_the_file_the_four_cards_show_the_defaults_and_none_is_dimmed() {
    let page = acessibilidade::page(&config_dir("acessibilidade-defaults"));
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str()),
        ("acessibilidade", "Aparência do compositor", "Acessibilidade")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.path.join("."), s.value.to_string(), s.dimmed.is_some()))
        .collect();
    assert_eq!(
        shown,
        [
            ("accessibility.text_scale".to_owned(), "1.0".to_owned(), false),
            (
                "accessibility.high_contrast".to_owned(),
                "false".to_owned(),
                false
            ),
            (
                "accessibility.reduce_motion".to_owned(),
                "false".to_owned(),
                false
            ),
            (
                "accessibility.screen_reader".to_owned(),
                "false".to_owned(),
                false
            ),
        ]
    );
    // the three sizes the file takes: 1, 1.25 and 1.5
    let Control::Slider { min, max, step } = page.settings[0].control else {
        panic!("a slider");
    };
    assert_eq!((min, max, step), (1.0, 1.5, 0.25));
    assert!(
        page.settings[1..]
            .iter()
            .all(|s| matches!(s.control, Control::Switch))
    );
}

#[test]
fn the_cards_write_their_keys_in_place_and_the_configuration_reads_them() {
    let dir = config_dir("acessibilidade-write");
    let file = dir.join("appearance.toml");
    std::fs::write(&file, "# o meu\ncolor_scheme = \"light\" # claro\n").unwrap();
    let page = acessibilidade::page(&dir);
    let option = |key: &str| page.settings.iter().find(|s| s.path[1] == key).unwrap();
    change(&dir, option("text_scale"), Some(value(1.5))).unwrap();
    change(&dir, option("high_contrast"), Some(value(true))).unwrap();
    change(&dir, option("reduce_motion"), Some(value(true))).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# o meu") && text.contains("color_scheme = \"light\" # claro"),
        "{text}"
    );
    let loaded = koema_config::load(&dir, &Appearance::default());
    assert_eq!(loaded.errors, vec![]);
    let a = loaded.config.accessibility;
    assert_eq!(
        (a.text_scale, a.high_contrast, a.reduce_motion),
        (1.5, true, true)
    );
}

#[test]
fn with_less_movement_on_the_animations_page_is_dimmed_and_leads_here_without_losing_its_values() {
    let dir = config_dir("acessibilidade-animations");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[animations]\nenabled = true\nduration_factor = 2\n",
    )
    .unwrap();
    let before = animations::page(&dir, None);
    assert!(before.settings.iter().all(|s| s.dimmed.is_none()));

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nreduce_motion = true\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    for setting in &page.settings {
        let dimmed = setting.dimmed.as_ref().expect("dimmed");
        assert!(dimmed.why.contains("Acessibilidade"), "{}", dimmed.why);
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::Setting {
                page: "acessibilidade",
                path: acessibilidade::REDUCE_MOTION,
            })
        );
    }
    // what is stored is still shown: the file was not touched
    let values = |p: &koema_painel::Page| p.settings.iter().map(|s| s.value.to_string()).collect::<Vec<_>>();
    assert_eq!(values(&page), values(&before));
}

#[test]
fn the_page_and_its_cards_are_found_by_the_search() {
    let pages = koema_painel::pages(&config_dir("acessibilidade-search"));
    let named: Vec<_> = koema_painel::pages_named(&pages, "acessibilidade")
        .into_iter()
        .map(|p| pages[p].id)
        .collect();
    assert_eq!(named, ["acessibilidade"]);
    for text in [
        "texto grande",
        "alto contraste",
        "menos movimento",
        "LEITOR DE TELA",
    ] {
        let found: Vec<_> = search(&pages, text)
            .into_iter()
            .filter(|(p, _)| pages[*p].id == "acessibilidade")
            .collect();
        assert!(!found.is_empty(), "typed {text:?}");
    }
}
