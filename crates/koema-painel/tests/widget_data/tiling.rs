//! The Tiling page: `koema-comp.toml` and the folder `layouts/` go in, its cards and the windows
//! drawn on top come out.

use koema_config::{
    koema_comp::{KoemaComp, RuleAction, RuleChange, RuleDraft, Tiling},
    toml_edit::value,
};
use koema_painel::{Control, Lead, change, tiling};

use super::config_dir;

const LAYOUT: &str = "[[column]]\nkind = \"primary\"\n[[column]]\nkind = \"rest\"\n";

fn names(control: &Control) -> Vec<(&str, &str)> {
    let Control::Names(choices) = control else {
        panic!("a list of names: {control:?}");
    };
    (choices.iter())
        .map(|(choice, label)| (choice.as_str(), label.as_str()))
        .collect()
}

#[test]
fn without_the_file_each_option_shows_its_default_and_its_control() {
    let page = tiling::page(&config_dir("tiling-defaults"));
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str()),
        ("tiling", "Janelas", "Tiling")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.name.as_str(), s.value.to_string(), s.section.as_deref()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Layout padrão", "\"bsp\"".to_owned(), Some("Para as Áreas novas")),
            ("Espaço entre as janelas", "8".into(), Some("Espaço e margem")),
            ("Margem", "8".into(), None),
            ("Largura da borda", "2".into(), Some("Borda")),
            ("Borda da janela em foco", "\"#42a5f5\"".into(), None),
            ("Borda das janelas sem foco", "\"#808080\"".into(), None),
            ("Borda da janela em monóculo", "\"#ff3399\"".into(), None),
            ("Borda da janela flutuante", "\"#f5f5a5\"".into(), None),
            (
                "Aba da janela mostrada",
                "\"#42a5f5\"".into(),
                Some("Barra de abas")
            ),
            ("Título da aba mostrada", "\"#000000\"".into(), None),
            ("Foco segue o mouse", "false".into(), Some("Mouse e foco")),
            ("Mouse segue o foco", "false".into(), None),
            (
                "Janelas sem foco transparentes",
                "false".into(),
                Some("Transparência")
            ),
            ("Opacidade das janelas sem foco", "90".into(), None),
            (
                "Regras por aplicativo",
                "[]".into(),
                Some("Regras por aplicativo")
            ),
        ]
    );
    // the seven, by the names the Ilha's widget shows
    assert_eq!(
        names(&page.settings[0].control),
        [
            ("bsp", "BSP"),
            ("columns", "Colunas"),
            ("rows", "Linhas"),
            ("vertical_stack", "Pilha vertical"),
            ("horizontal_stack", "Pilha horizontal"),
            ("ultrawide_vertical_stack", "Pilha para ultrawide"),
            ("grid", "Grade"),
        ]
    );
    // each slider goes as far as its key takes
    let slider = |max| Control::Slider {
        min: 0.0,
        max,
        step: 1.0,
    };
    let controls: Vec<_> = page.settings[1..].iter().map(|s| &s.control).collect();
    assert_eq!(controls[..3], [&slider(100.0), &slider(100.0), &slider(16.0)]);
    assert!(controls[3..9].iter().all(|control| **control == Control::Color));
    assert_eq!(*controls[9], Control::Switch);
    assert_eq!(*controls[10], Control::Switch);
    assert_eq!(*controls[11], Control::Switch);
    let opacity = Control::Slider {
        min: 50.0,
        max: 100.0,
        step: 5.0,
    };
    assert_eq!(*controls[12], opacity);
    assert_eq!(*controls[13], Control::Rules(vec![]));
    for setting in &page.settings {
        assert_eq!(setting.file, "koema-comp.toml");
        assert!(!setting.written && setting.dimmed.is_none(), "{}", setting.name);
        assert!(setting.error.is_none(), "{}", setting.name);
        assert!(!setting.description.contains('\n'), "{}", setting.name);
    }
    assert_eq!(page.tiling, Some(Tiling::default()));
    assert!(page.preview.is_none());
}

#[test]
fn the_file_values_show_and_the_windows_on_top_are_drawn_with_them() {
    let dir = config_dir("tiling-file");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[tiling]\ndefault_layout = \"grid\"\ngap = 20\nmargin = 0\nborder_width = 5\n\
         border_active = \"#010203\"\nborder_floating = \"#0a0b0c\"\n",
    )
    .unwrap();
    let page = tiling::page(&dir);
    let values: Vec<_> = page.settings[..5].iter().map(|s| s.value.to_string()).collect();
    assert_eq!(values, ["\"grid\"", "20", "0", "5", "\"#010203\""]);
    let drawn = page.tiling.unwrap();
    assert_eq!((drawn.gap, drawn.margin, drawn.border_width), (20, 0, 5));
    assert_eq!(drawn.border_active, [1, 2, 3]);
    assert_eq!(drawn.border_floating, [10, 11, 12]);
    // what the file leaves out, at its default
    assert_eq!(drawn.border_unfocused, Tiling::default().border_unfocused);
    assert_eq!(drawn.border_monocle, Tiling::default().border_monocle);
}

/// A value out of a slider's range is not the one in force: the card says so and shows the
/// default, as any page does, and the file stays as it is until the user moves the slider.
#[test]
fn a_value_out_of_range_is_said_on_its_card() {
    let dir = config_dir("tiling-range");
    std::fs::write(dir.join("koema-comp.toml"), "[tiling]\ngap = 500\n").unwrap();
    let page = tiling::page(&dir);
    assert_eq!(page.settings[1].value.to_string(), "8");
    assert!(page.settings[1].error.is_some());
    assert_eq!(page.tiling.unwrap().gap, 8);
}

#[test]
fn the_layouts_of_the_folder_are_listed_after_the_seven_and_follow_its_files() {
    let dir = config_dir("tiling-folder");
    let layouts = dir.join("layouts");
    std::fs::create_dir_all(&layouts).unwrap();
    std::fs::write(layouts.join("meu.toml"), LAYOUT).unwrap();
    std::fs::write(layouts.join("amplo.toml"), LAYOUT).unwrap();
    // not a layout: left out, Koema Comp says why in the Faixa de erros
    std::fs::write(layouts.join("quebrado.toml"), "[[column]\n").unwrap();
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[tiling]\ndefault_layout = \"meu\"\n",
    )
    .unwrap();
    let page = tiling::page(&dir);
    let listed = names(&page.settings[0].control);
    assert_eq!(listed.len(), 9, "{listed:?}");
    assert_eq!(listed[7..], [("amplo", "amplo"), ("meu", "meu")]);
    assert_eq!(page.settings[0].value.to_string(), "\"meu\"");
    assert_eq!(page.settings[0].error, None);

    // the file gone: its name stays listed, as the file has it, with Koema Comp's reason
    std::fs::remove_file(layouts.join("meu.toml")).unwrap();
    let page = tiling::page(&dir);
    let listed = names(&page.settings[0].control);
    assert_eq!(listed[7..], [("amplo", "amplo"), ("meu", "meu")]);
    assert_eq!(page.settings[0].value.to_string(), "\"meu\"");
    assert_eq!(page.settings[0].error, Some(Tiling::no_such_layout()));
    assert!(page.settings[0].dimmed.is_none(), "another can be chosen");
}

#[test]
fn each_option_writes_its_key_alone_and_goes_back_to_its_default() {
    let dir = config_dir("tiling-change");
    let file = dir.join("koema-comp.toml");
    let start = "# o meu arquivo\n[frame]\nshadow = false # sem sombra\n";
    std::fs::write(&file, start).unwrap();
    let new = [
        value("rows"),
        value(30),
        value(40),
        value(7),
        value("#111111"),
        value("#222222"),
        value("#333333"),
        value("#444444"),
        value("#555555"),
        value("#666666"),
        value(true),
        value(true),
        value(true),
        value(70),
    ];
    for (i, item) in new.iter().enumerate() {
        change(&dir, &tiling::page(&dir).settings[i], Some(item.clone())).unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(start), "{text}");
    let read = koema_config::load(&dir, &KoemaComp::default());
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    let tiling = read.config.tiling;
    assert_eq!(tiling.default_layout.name(), "rows");
    assert_eq!((tiling.gap, tiling.margin, tiling.border_width), (30, 40, 7));
    assert_eq!(
        [
            tiling.border_active,
            tiling.border_unfocused,
            tiling.border_monocle,
            tiling.border_floating,
            tiling.tab_active,
            tiling.tab_active_text
        ],
        [[0x11; 3], [0x22; 3], [0x33; 3], [0x44; 3], [0x55; 3], [0x66; 3]]
    );
    let page = tiling::page(&dir);
    assert!(tiling.focus_follows_mouse && tiling.mouse_follows_focus);
    assert_eq!(
        (tiling.transparent_unfocused, tiling.unfocused_opacity),
        (true, 70)
    );
    assert!(page.settings[..14].iter().all(|s| s.written && s.resettable()));

    // each card's Voltar ao padrão takes its key out
    for i in 0..new.len() {
        change(&dir, &tiling::page(&dir).settings[i], None).unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(start), "{text}");
    assert_eq!(text.matches('=').count(), 1, "only the user's own key: {text}");
    assert_eq!(
        koema_config::load(&dir, &KoemaComp::default()).config.tiling,
        Tiling::default()
    );
    assert!(tiling::page(&dir).settings.iter().all(|s| !s.written));
}

/// The card of the rules, the page's last.
fn rules_card(page: &koema_painel::Page) -> &koema_painel::Setting {
    page.settings.last().unwrap()
}

/// The rows of the rules' card: each rule in words, and its error.
fn rules(page: &koema_painel::Page) -> Vec<(&str, Option<&str>)> {
    let Control::Rules(rows) = &rules_card(page).control else {
        panic!("the rules: {:?}", rules_card(page).control);
    };
    rows.iter()
        .map(|row| (row.shown.as_str(), row.error.as_deref()))
        .collect()
}

#[test]
fn the_rules_of_the_file_show_in_its_order_in_words_each_with_its_error() {
    let dir = config_dir("tiling-rules");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[[tiling.rules]]\napp_id = \"org.gnome.Calculator\"\naction = \"float\"\n\
         [[tiling.rules]]\napp_id = { starts_with = \"org.kde\" }\ntitle = { contains = \"Salvar\" }\n\
         action = \"ignore\"\nworkspace = 2\n\
         [[tiling.rules]]\ntitle = { regex = \"(\" }\nworkspace = 3\n\
         [[tiling.rules]]\ntitle = { ends_with = \"fim\" }\n",
    )
    .unwrap();
    let page = tiling::page(&dir);
    assert_eq!(
        rules(&page),
        [
            ("Aplicativo igual a \"org.gnome.Calculator\" → Flutuar", None),
            (
                "Aplicativo começa com \"org.kde\" e Título contém \"Salvar\" → Ignorar · Abrir na Área 2",
                None
            ),
            (
                "Título casa com a regex \"(\" → Abrir na Área 3",
                Some("title: a regex não é válida")
            ),
            (
                "Título termina com \"fim\" → nada",
                Some("uma regra precisa de action, de workspace ou dos dois")
            ),
        ]
    );
    // the errors are on the rows, not on the card, and the list can be changed
    let card = rules_card(&page);
    assert!(card.error.is_none() && card.dimmed.is_none(), "{card:?}");
}

#[test]
fn the_rules_change_by_their_place_in_the_file_and_one_not_valid_is_refused() {
    let dir = config_dir("tiling-rules-change");
    let file = dir.join("koema-comp.toml");
    // the first is not valid: Koema Comp has one rule, the file two
    std::fs::write(
        &file,
        "[[tiling.rules]]\napp_id = { regex = \"(\" }\naction = \"float\"\n\
         [[tiling.rules]]\napp_id = \"b\"\naction = \"ignore\"\n",
    )
    .unwrap();
    let draft = |app_id: &str| RuleDraft {
        app_id: Some(("equals".to_owned(), app_id.to_owned())),
        action: Some(RuleAction::Float),
        ..RuleDraft::default()
    };
    tiling::change(&dir, RuleChange::Add(draft("c"))).unwrap();
    // put right by its place in the file
    tiling::change(&dir, RuleChange::Replace(0, draft("a"))).unwrap();
    tiling::change(&dir, RuleChange::Swap(1, 2)).unwrap();
    let shown: Vec<String> = rules(&tiling::page(&dir))
        .iter()
        .map(|(shown, _)| shown.to_string())
        .collect();
    assert_eq!(
        shown,
        [
            "Aplicativo igual a \"a\" → Flutuar",
            "Aplicativo igual a \"c\" → Flutuar",
            "Aplicativo igual a \"b\" → Ignorar"
        ]
    );
    let before = std::fs::read_to_string(&file).unwrap();
    let wrong = RuleDraft {
        app_id: Some(("regex".to_owned(), "[".to_owned())),
        ..draft("")
    };
    let refused = tiling::change(&dir, RuleChange::Add(wrong)).unwrap_err();
    assert_eq!(refused.reason, "app_id: a regex não é válida");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    tiling::change(&dir, RuleChange::Remove(0)).unwrap();
    assert_eq!(rules(&tiling::page(&dir)).len(), 2);
    assert!(koema_config::load(&dir, &KoemaComp::default()).errors.is_empty());
}

#[test]
fn rules_written_another_way_are_dimmed_with_the_way_to_the_file() {
    let dir = config_dir("tiling-rules-inline");
    let file = dir.join("koema-comp.toml");
    std::fs::write(
        &file,
        "[tiling]\nrules = [{ app_id = \"a\", action = \"float\" }]\n",
    )
    .unwrap();
    let page = tiling::page(&dir);
    let card = rules_card(&page);
    assert_eq!(card.control, Control::Rules(vec![]));
    let dimmed = card.dimmed.as_ref().expect("dimmed");
    assert!(
        dimmed.why.ends_with("precisa ser uma lista de [[tiling.rules]]"),
        "{}",
        dimmed.why
    );
    assert_eq!(dimmed.leads_to, Some(Lead::File(file)));
}
