//! The Luz noturna page: `koema-comp.toml`'s `[night_light]` goes in, the four cards come out.

use koema_config::toml_edit::value;
use koema_painel::{Control, change, luz_noturna, search};

use super::config_dir;

#[test]
fn without_the_file_the_four_cards_show_the_defaults_and_only_the_mode_is_not_dimmed() {
    let page = luz_noturna::page(&config_dir("luz-defaults"));
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str(), page.icon),
        (
            "luz-noturna",
            "Dispositivos",
            "Luz noturna",
            "night-light-symbolic"
        )
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.path.join("."), s.value.to_string(), s.dimmed.is_some()))
        .collect();
    assert_eq!(
        shown,
        [
            ("night_light.mode".to_owned(), "\"off\"".to_owned(), false),
            ("night_light.from".to_owned(), "\"20:00\"".to_owned(), true),
            ("night_light.to".to_owned(), "\"06:00\"".to_owned(), true),
            ("night_light.temperature".to_owned(), "4000".to_owned(), true),
        ]
    );
    // short labels: the narrow window has little room
    let Control::Segmented(modes) = &page.settings[0].control else {
        panic!("the mode is side by side");
    };
    assert_eq!(
        modes.iter().map(|(_, label)| label.as_str()).collect::<Vec<_>>(),
        ["Desligada", "Ligada", "Agendada"]
    );
    assert!(modes.iter().all(|(_, label)| label.len() <= 10));
}

#[test]
fn the_schedule_lights_the_times_and_a_time_of_the_file_is_in_the_list_all_the_same() {
    let dir = config_dir("luz-schedule");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[night_light]\nmode = \"schedule\"\nfrom = \"21:10\"\n",
    )
    .unwrap();
    let page = luz_noturna::page(&dir);
    assert!(page.settings[1..3].iter().all(|s| s.dimmed.is_none()));
    assert!(page.settings[3].dimmed.is_none());
    let Control::Names(times) = &page.settings[1].control else {
        panic!("a list of times");
    };
    assert_eq!(times.len(), 49);
    assert!(times.contains(&("21:10".to_owned(), "21:10".to_owned())));
    assert_eq!(times[0].0, "00:00");

    // "on": the times wait, the intensity does not
    std::fs::write(dir.join("koema-comp.toml"), "[night_light]\nmode = \"on\"\n").unwrap();
    let page = luz_noturna::page(&dir);
    assert!(page.settings[1].dimmed.is_some() && page.settings[3].dimmed.is_none());
}

#[test]
fn the_cards_write_their_keys_in_place_and_koema_comp_reads_them() {
    let dir = config_dir("luz-write");
    let file = dir.join("koema-comp.toml");
    std::fs::write(
        &file,
        "# o meu Koema Comp\n[night_light]\nmode = \"schedule\" # sempre\n",
    )
    .unwrap();
    let page = luz_noturna::page(&dir);
    let option = |path: &str| page.settings.iter().find(|s| s.path[1] == path).unwrap();
    change(&dir, option("to"), Some(value("07:30"))).unwrap();
    change(&dir, option("temperature"), Some(value(3000))).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# o meu Koema Comp") && text.contains("mode = \"schedule\" # sempre"),
        "{text}"
    );
    let light = koema_config::load(&dir, &koema_config::koema_comp::KoemaComp::default())
        .config
        .night_light;
    assert_eq!((light.to, light.temperature), (7 * 60 + 30, 3000));
}

#[test]
fn the_page_and_its_cards_are_found_by_the_search() {
    let pages = koema_painel::pages(&config_dir("luz-search"));
    let named: Vec<_> = koema_painel::pages_named(&pages, "luz noturna")
        .into_iter()
        .map(|p| pages[p].id)
        .collect();
    assert_eq!(named, ["luz-noturna"]);
    for text in ["luz", "noturna", "LUZ NOTURNA", "intensidade"] {
        let found: Vec<_> = search(&pages, text)
            .into_iter()
            .filter(|(p, _)| pages[*p].id == "luz-noturna")
            .collect();
        assert!(!found.is_empty(), "typed {text:?}");
    }
}
