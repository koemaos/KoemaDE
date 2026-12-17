//! `[tiling]` of `koema-comp.toml`: the gap, the margin and the border, and
//! the rules; the layouts of `layouts/`.

use std::path::{Path, PathBuf};

use koema_config::{
    koema_comp::{
        Column, CustomLayout, KoemaComp, Pattern, Rule, RuleAction, RuleChange, RuleDraft, Tiling,
        TilingLayout, change_rules, read_tiling_layouts, written_rules,
    },
    load,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_file_sets_the_gap_the_margin_and_the_border() {
    let dir = config_dir("tiling-room");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[tiling]\ngap = 0\nmargin = 100\nborder_width = 16\nborder_active = \"#0000FF\"\n\
         border_unfocused = \"#010203\"\nborder_monocle = \"#ff0000\"\nborder_floating = \"#00ff00\"\n\
         tab_active = \"#123456\"\ntab_active_text = \"#fefefe\"\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(
        loaded.config.tiling,
        Tiling {
            gap: 0,
            margin: 100,
            border_width: 16,
            border_active: [0, 0, 255],
            border_unfocused: [1, 2, 3],
            border_monocle: [255, 0, 0],
            border_floating: [0, 255, 0],
            tab_active: [0x12, 0x34, 0x56],
            tab_active_text: [0xfe, 0xfe, 0xfe],
            ..Tiling::default()
        }
    );
}

#[test]
fn an_invalid_value_is_an_error_of_its_key_which_keeps_the_value_in_force() {
    let dir = config_dir("tiling-room-invalid");
    let in_force = KoemaComp {
        tiling: Tiling {
            gap: 4,
            border_active: [1, 1, 1],
            ..Tiling::default()
        },
        ..KoemaComp::default()
    };
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[tiling]\ngap = -1\nmargin = 101\nborder_width = 17\nborder_active = \"blue\"\n\
         border_monocle = \"#ff00\"\ntab_active = \"azul\"\ntab_active_text = 3\n",
    )
    .unwrap();
    let loaded = load(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    let errors: Vec<_> = loaded
        .errors
        .iter()
        .map(|e| (e.line, e.reason.as_str()))
        .collect();
    assert_eq!(
        errors,
        [
            (Some(2), "gap: precisa ser um número inteiro de 0 a 100"),
            (Some(3), "margin: precisa ser um número inteiro de 0 a 100"),
            (Some(4), "border_width: precisa ser um número inteiro de 0 a 16"),
            (Some(5), "border_active: precisa ser uma cor como \"#42a5f5\""),
            (Some(6), "border_monocle: precisa ser uma cor como \"#42a5f5\""),
            (Some(7), "tab_active: precisa ser uma cor como \"#42a5f5\""),
            (Some(8), "tab_active_text: precisa ser uma cor como \"#42a5f5\""),
        ]
    );
}

/// The maintainer's decision: a narrower room than Komorebi's,
/// with its colours.
#[test]
fn by_default_the_gap_and_the_margin_are_8_and_the_border_2() {
    let tiling = Tiling::default();
    assert_eq!((tiling.gap, tiling.margin, tiling.border_width), (8, 8, 2));
    assert_eq!(tiling.border_active, [0x42, 0xa5, 0xf5]);
    assert_eq!(
        (tiling.tab_active, tiling.tab_active_text),
        ([0x42, 0xa5, 0xf5], [0, 0, 0])
    );
}

fn pattern(comparison: &str, text: &str) -> Pattern {
    match comparison {
        "equals" => Pattern::Equals(text.into()),
        "starts_with" => Pattern::StartsWith(text.into()),
        "ends_with" => Pattern::EndsWith(text.into()),
        "contains" => Pattern::Contains(text.into()),
        _ => Pattern::Regex(regex::Regex::new(text).unwrap()),
    }
}

/// The five comparisons, case counting.
#[test]
fn each_comparison_matches_with_case_counting() {
    let cases = [
        ("equals", "firefox", "firefox", true),
        ("equals", "firefox", "Firefox", false),
        ("equals", "firefox", "firefox-esr", false),
        ("starts_with", "org.kde.", "org.kde.dolphin", true),
        ("starts_with", "org.kde.", "Org.kde.dolphin", false),
        ("ends_with", "- Mozilla Firefox", "Início - Mozilla Firefox", true),
        (
            "ends_with",
            "- Mozilla Firefox",
            "Início - mozilla firefox",
            false,
        ),
        ("contains", "Calc", "LibreOffice Calc", true),
        ("contains", "Calc", "libreoffice calc", false),
        ("regex", "^Steam$", "Steam", true),
        ("regex", "^Steam$", "steam", false),
        ("regex", "Steam", "Amigos do Steam", true),
        ("regex", "(?i)steam", "STEAM", true),
    ];
    for (comparison, text, window, matches) in cases {
        assert_eq!(
            pattern(comparison, text).matches(window),
            matches,
            "{comparison} {text:?} on {window:?}"
        );
    }
}

/// An empty text matches only an empty one with equals, and every text
/// with the others; a window with no title or app id is the empty text.
#[test]
fn an_empty_text_on_either_side() {
    assert!(pattern("equals", "").matches(""));
    assert!(!pattern("equals", "").matches("firefox"));
    for comparison in ["starts_with", "ends_with", "contains", "regex"] {
        assert!(pattern(comparison, "").matches("firefox"), "{comparison}");
        assert!(pattern(comparison, "").matches(""), "{comparison}");
    }
    for comparison in ["equals", "starts_with", "ends_with", "contains", "regex"] {
        assert!(!pattern(comparison, "firefox").matches(""), "{comparison}");
    }
}

fn rule(app_id: Option<Pattern>, title: Option<Pattern>, action: RuleAction) -> Rule {
    Rule {
        app_id,
        title,
        action: Some(action),
        workspace: None,
    }
}

/// A rule with both fields matches only when both do, and the first rule
/// that matches decides.
#[test]
fn both_fields_must_match_and_the_first_rule_matching_decides() {
    let tiling = Tiling {
        rules: vec![
            rule(
                Some(pattern("equals", "firefox")),
                Some(pattern("contains", "Picture-in-Picture")),
                RuleAction::Ignore,
            ),
            rule(None, Some(pattern("starts_with", "Abrir")), RuleAction::Float),
            rule(Some(pattern("equals", "firefox")), None, RuleAction::Ignore),
            rule(Some(pattern("equals", "firefox")), None, RuleAction::Float),
        ],
        ..Tiling::default()
    };
    let rule_for = |app_id, title| tiling.rule_for(app_id, title).and_then(|rule| rule.action);
    assert_eq!(
        rule_for("firefox", "Picture-in-Picture"),
        Some(RuleAction::Ignore)
    );
    assert_eq!(
        rule_for("kate", "Picture-in-Picture"),
        None,
        "only the title matches"
    );
    assert_eq!(
        rule_for("firefox", "Abrir arquivo"),
        Some(RuleAction::Float),
        "the second before the third"
    );
    assert_eq!(
        rule_for("firefox", "Início"),
        Some(RuleAction::Ignore),
        "the third before the fourth"
    );
    assert_eq!(Tiling::default().rule_for("firefox", "Início"), None);
}

/// The file's rules, each comparison as it writes it.
#[test]
fn the_file_gives_the_rules_in_its_order() {
    let dir = config_dir("tiling-rules");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[[tiling.rules]]\napp_id = \"org.gnome.Calculator\"\naction = \"float\"\n\n\
         [[tiling.rules]]\napp_id = { starts_with = \"org.kde.\" }\ntitle = { regex = \"^Abrir\" }\naction = \"ignore\"\n\n\
         [[tiling.rules]]\ntitle = { equals = \"Steam\" }\naction = \"float\"\n\n\
         [[tiling.rules]]\napp_id = { ends_with = \".exe\" }\ntitle = { contains = \"Setup\" }\naction = \"float\"\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.warnings, vec![]);
    assert_eq!(
        loaded.config.tiling.rules,
        [
            rule(
                Some(pattern("equals", "org.gnome.Calculator")),
                None,
                RuleAction::Float
            ),
            rule(
                Some(pattern("starts_with", "org.kde.")),
                Some(pattern("regex", "^Abrir")),
                RuleAction::Ignore
            ),
            rule(None, Some(pattern("equals", "Steam")), RuleAction::Float),
            rule(
                Some(pattern("ends_with", ".exe")),
                Some(pattern("contains", "Setup")),
                RuleAction::Float
            ),
        ]
    );
}

/// An invalid rule is an error on its line, with its number, and is left
/// out; the others are in force.
#[test]
fn an_invalid_rule_is_an_error_with_its_number_and_the_others_stay() {
    let dir = config_dir("tiling-rules-invalid");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n\
         [[tiling.rules]]\napp_id = \"b\"\nclass = \"b\"\naction = \"float\"\n\
         [[tiling.rules]]\napp_id = \"c\"\naction = \"tile\"\n\
         [[tiling.rules]]\ntitle = { regex = \"(\" }\naction = \"float\"\n\
         [[tiling.rules]]\naction = \"ignore\"\n\
         [[tiling.rules]]\napp_id = { like = \"f\" }\naction = \"float\"\n\
         [[tiling.rules]]\napp_id = \"g\"\n\
         [[tiling.rules]]\ntitle = \"h\"\naction = \"ignore\"\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    let errors: Vec<_> = loaded
        .errors
        .iter()
        .map(|e| (e.line, e.reason.as_str()))
        .collect();
    let comparison = "precisa ser um texto, ou uma comparação como { starts_with = \"…\" }: equals, \
                      starts_with, ends_with, contains ou regex";
    assert_eq!(
        errors,
        [
            (Some(4), "rules: regra 2: chave desconhecida: class".to_owned()),
            (
                Some(8),
                "rules: regra 3: action: precisa ser \"float\" ou \"ignore\"".to_owned()
            ),
            (Some(11), "rules: regra 4: title: a regex não é válida".to_owned()),
            (
                Some(14),
                "rules: regra 5: uma regra precisa de app_id, de title ou dos dois".to_owned()
            ),
            (Some(16), format!("rules: regra 6: app_id: {comparison}")),
            (
                Some(19),
                "rules: regra 7: uma regra precisa de action, de workspace ou dos dois".to_owned()
            ),
        ]
        .iter()
        .map(|(line, reason)| (*line, reason.as_str()))
        .collect::<Vec<_>>()
    );
    assert_eq!(
        loaded.config.tiling.rules,
        [
            rule(Some(pattern("equals", "a")), None, RuleAction::Float),
            rule(None, Some(pattern("equals", "h")), RuleAction::Ignore),
        ]
    );
}

/// `rules` that is not a list of tables keeps the rules in force.
#[test]
fn rules_that_are_not_a_list_keep_the_ones_in_force() {
    let dir = config_dir("tiling-rules-not-a-list");
    let in_force = KoemaComp {
        tiling: Tiling {
            rules: vec![rule(Some(pattern("equals", "a")), None, RuleAction::Float)],
            ..Tiling::default()
        },
        ..KoemaComp::default()
    };
    std::fs::write(dir.join("koema-comp.toml"), "[tiling]\nrules = 3\n").unwrap();
    let loaded = load(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(
        loaded.errors[0].reason,
        "rules: precisa ser uma lista de [[tiling.rules]]"
    );
}

/// `workspace` alone or with an `action`, from 1 to 10, the Áreas de
/// Trabalho `[workspaces]` lets a monitor start with; past that, or not a number, the rule is
/// an error of its own.
#[test]
fn a_rule_may_give_an_area_alone_or_with_an_action_from_1_to_10() {
    let dir = config_dir("tiling-rules-workspace");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[[tiling.rules]]\napp_id = \"a\"\nworkspace = 2\n\
         [[tiling.rules]]\napp_id = \"b\"\naction = \"float\"\nworkspace = 10\n\
         [[tiling.rules]]\napp_id = \"c\"\nworkspace = 11\n\
         [[tiling.rules]]\napp_id = \"d\"\nworkspace = 0\n\
         [[tiling.rules]]\napp_id = \"e\"\nworkspace = \"2\"\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    let errors: Vec<_> = loaded
        .errors
        .iter()
        .map(|e| (e.line, e.reason.as_str()))
        .collect();
    let range = "precisa ser um número inteiro de 1 a 10";
    assert_eq!(
        errors,
        [
            (Some(8), format!("rules: regra 3: workspace: {range}")),
            (Some(11), format!("rules: regra 4: workspace: {range}")),
            (Some(14), format!("rules: regra 5: workspace: {range}")),
        ]
        .iter()
        .map(|(line, reason)| (*line, reason.as_str()))
        .collect::<Vec<_>>()
    );
    let a = Rule {
        app_id: Some(pattern("equals", "a")),
        title: None,
        action: None,
        workspace: Some(2),
    };
    let b = Rule {
        workspace: Some(10),
        ..rule(Some(pattern("equals", "b")), None, RuleAction::Float)
    };
    assert_eq!(loaded.config.tiling.rules, [a.clone(), b]);
    assert_eq!(
        loaded.config.tiling.rule_for("a", ""),
        Some(&a),
        "no action, only the Área"
    );
}

/// The example layout is the documented one, and valid.
#[test]
fn the_example_layout_is_the_tickets_and_valid() {
    let (layouts, errors) = read_tiling_layouts(&Path::new(env!("CARGO_MANIFEST_DIR")).join("example"));
    assert_eq!(errors, vec![]);
    let columns = vec![
        Column::Primary { width: Some(45) },
        Column::Secondary { windows: 2 },
        Column::Rest,
    ];
    let leitura = CustomLayout {
        name: "leitura".into(),
        columns,
    };
    assert_eq!(layouts.iter().map(|l| &**l).collect::<Vec<_>>(), [&leitura]);
}

/// Each `.toml` file of `layouts/` is a layout named after the file, in the
/// order of the names; without `width` or `windows`, an equal share and one window. A file that
/// is not valid is no layout and is an error with its file, its line when it has one, and why:
/// at least one column, exactly one primary and one rest, the rest last (note 01, §8), the name
/// of none of the seven. Other files and folders are not read.
#[test]
fn each_valid_file_of_the_folder_is_a_layout_and_each_invalid_one_an_error() {
    let dir = config_dir("tiling-layouts");
    let layouts = dir.join("layouts");
    std::fs::create_dir_all(layouts.join("pasta.toml")).unwrap();
    let primary = "[[column]]\nkind = \"primary\"\n";
    let rest = "[[column]]\nkind = \"rest\"\n";
    let secondary = "[[column]]\nkind = \"secondary\"\n";
    for (name, text) in [
        (
            "b.toml",
            format!("{secondary}windows = 3\n{primary}width = 30\n{rest}"),
        ),
        ("a.toml", format!("{primary}{rest}")),
        ("notas.txt", String::new()),
        ("bsp.toml", format!("{primary}{rest}")),
        ("vazio.toml", String::new()),
        ("sem_principal.toml", format!("{secondary}{rest}")),
        ("duas_principais.toml", format!("{primary}{primary}{rest}")),
        ("resto_no_meio.toml", format!("{primary}{rest}{secondary}")),
        ("dois_restos.toml", format!("{primary}{rest}{rest}")),
        (
            "tipo.toml",
            format!("{primary}[[column]]\nkind = \"main\"\n{rest}"),
        ),
        ("chave.toml", format!("{primary}{secondary}width = 3\n{rest}")),
        ("largura.toml", format!("{primary}width = 95\n{rest}")),
        ("janelas.toml", format!("{primary}{secondary}windows = 0\n{rest}")),
        ("topo.toml", format!("name = \"x\"\n{primary}{rest}")),
        ("sintaxe.toml", format!("[[column]\n{rest}")),
    ] {
        std::fs::write(layouts.join(name), text).unwrap();
    }
    let (read, errors) = read_tiling_layouts(&dir);
    let names: Vec<_> = read.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(
        read[1].columns,
        [
            Column::Secondary { windows: 3 },
            Column::Primary { width: Some(30) },
            Column::Rest
        ]
    );
    assert_eq!(read[0].columns, [Column::Primary { width: None }, Column::Rest]);
    let errors: Vec<_> = errors
        .iter()
        .map(|e| {
            let file = e.file.strip_prefix(&layouts).unwrap().to_str().unwrap();
            (file, e.line, e.reason.as_str())
        })
        .collect();
    let one_primary = "um layout precisa de exatamente uma coluna com kind = \"primary\"";
    let one_rest = "um layout precisa de exatamente uma coluna com kind = \"rest\", a última";
    assert_eq!(
        errors[..12],
        [
            (
                "bsp.toml",
                None,
                "o nome do arquivo é o de um layout embutido; dê outro nome a ele"
            ),
            ("chave.toml", Some(3), "chave desconhecida: width"),
            ("dois_restos.toml", None, one_rest),
            ("duas_principais.toml", None, one_primary),
            (
                "janelas.toml",
                Some(3),
                "windows: precisa ser um número inteiro de 1 a 100"
            ),
            (
                "largura.toml",
                Some(1),
                "width: precisa ser um número inteiro de 10 a 90"
            ),
            ("resto_no_meio.toml", None, one_rest),
            ("sem_principal.toml", None, one_primary),
            // the syntax's, in the words of the configuration files
            (
                "sintaxe.toml",
                Some(1),
                "o arquivo não é TOML válido: falta o ] da tabela"
            ),
            (
                "tipo.toml",
                Some(3),
                "kind: precisa ser \"primary\", \"secondary\" ou \"rest\""
            ),
            ("topo.toml", Some(1), "chave desconhecida: name"),
            (
                "vazio.toml",
                None,
                "um layout precisa de pelo menos uma [[column]]"
            ),
        ]
    );
    assert_eq!(errors.len(), 12);
}

/// `default_layout` takes the name of a layout of `layouts/`, with its line,
/// which only Koema Comp, reading the folder, finds; a name must be a text, not empty.
#[test]
fn the_default_layout_may_name_a_layout_of_the_folder() {
    let dir = config_dir("tiling-default-custom");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[tiling]\ngap = 0\ndefault_layout = \"leitura\"\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    let tiling = loaded.config.tiling;
    assert_eq!(tiling.default_layout.name(), "leitura");
    assert!(matches!(tiling.default_layout, TilingLayout::Custom(_)));
    assert_eq!(tiling.default_layout_line, Some(3));

    for wrong in ["\"\"", "3"] {
        let text = format!("[tiling]\ndefault_layout = {wrong}\n");
        std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
        let loaded = load(&dir, &KoemaComp::default());
        assert_eq!(loaded.config.tiling.default_layout, TilingLayout::Bsp);
        let reasons: Vec<_> = loaded.errors.iter().map(|e| e.reason.as_str()).collect();
        assert_eq!(
            reasons,
            [
                "default_layout: precisa ser \"bsp\", \"columns\", \"rows\", \"vertical_stack\", \
                 \"horizontal_stack\", \"ultrawide_vertical_stack\", \"grid\" ou o nome de um layout \
                 da pasta layouts/"
            ]
        );
    }
}

/// A draft with `app_id` compared by `comparison`, and an action.
fn draft(comparison: &str, app_id: &str, action: RuleAction) -> RuleDraft {
    RuleDraft {
        app_id: Some((comparison.to_owned(), app_id.to_owned())),
        action: Some(action),
        ..RuleDraft::default()
    }
}

/// The file's rules as the Painel's editor lists them.
fn written(file: &Path) -> Vec<(RuleDraft, Option<String>)> {
    let rules = written_rules(&koema_config::document(file).unwrap()).unwrap();
    rules.into_iter().map(|rule| (rule.draft, rule.error)).collect()
}

/// The editor's list is the file's, in its order, a rule Koema Comp leaves out
/// among the others with the reason the Faixa de erros gives after its number, and what of it
/// could be read.
#[test]
fn the_rules_of_the_file_are_listed_in_its_order_the_invalid_ones_with_their_reason() {
    let dir = config_dir("tiling-written");
    let file = dir.join("koema-comp.toml");
    assert_eq!(written(&file), [], "no file");
    std::fs::write(
        &file,
        "[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n\
         [[tiling.rules]]\napp_id = { regex = \"(\" }\ntitle = { contains = \"t\" }\naction = \"ignore\"\n\
         [[tiling.rules]]\ntitle = { ends_with = \"z\" }\nworkspace = 3\n\
         [[tiling.rules]]\napp_id = \"sem nada\"\n",
    )
    .unwrap();
    let contains = |text: &str| Some(("contains".to_owned(), text.to_owned()));
    assert_eq!(
        written(&file),
        [
            (draft("equals", "a", RuleAction::Float), None),
            (
                RuleDraft {
                    title: contains("t"),
                    ..draft("regex", "(", RuleAction::Ignore)
                },
                Some("app_id: a regex não é válida".to_owned())
            ),
            (
                RuleDraft {
                    title: Some(("ends_with".to_owned(), "z".to_owned())),
                    workspace: Some(3),
                    ..RuleDraft::default()
                },
                None
            ),
            (
                RuleDraft {
                    app_id: Some(("equals".to_owned(), "sem nada".to_owned())),
                    ..RuleDraft::default()
                },
                Some("uma regra precisa de action, de workspace ou dos dois".to_owned())
            ),
        ]
    );
    // the same reasons, after each rule's number, are the file's errors
    let reasons: Vec<_> = (load(&dir, &KoemaComp::default()).errors.into_iter())
        .map(|error| error.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            "rules: regra 2: app_id: a regex não é válida",
            "rules: regra 4: uma regra precisa de action, de workspace ou dos dois"
        ]
    );
    // a list written another way is not the editor's to change
    std::fs::write(
        &file,
        "[tiling]\nrules = [{ app_id = \"a\", action = \"float\" }]\n",
    )
    .unwrap();
    assert!(written_rules(&koema_config::document(&file).unwrap()).is_none());
    let refused = change_rules(&file, RuleChange::Remove(0)).unwrap_err();
    assert_eq!(refused.reason, "precisa ser uma lista de [[tiling.rules]]");
}

/// Each change keeps the other rules, their comments and the rest of the
/// file; a rule takes the comment above it along; a new one is the last of the rules.
#[test]
fn a_change_to_the_rules_keeps_the_rest_of_the_file_and_each_rules_comment() {
    let dir = config_dir("tiling-change-rules");
    let file = dir.join("koema-comp.toml");
    let start = "# o meu arquivo\n\
                 [tiling]\ngap = 4 # justo\n\n\
                 # a calculadora\n[[tiling.rules]]\napp_id = \"calc\" # exato\naction = \"float\"\n\n\
                 # o terminal\n[[tiling.rules]]\napp_id = { starts_with = \"term\" }\nworkspace = 2\n\n\
                 [frame]\nshadow = false\n";
    std::fs::write(&file, start).unwrap();
    let read = || std::fs::read_to_string(&file).unwrap();

    // a new one: after the rules, before what follows them
    change_rules(&file, RuleChange::Add(draft("regex", "^x", RuleAction::Ignore))).unwrap();
    let added = start.replace(
        "\n[frame]",
        "\n[[tiling.rules]]\napp_id = { regex = \"^x\" }\naction = \"ignore\"\n\n[frame]",
    );
    assert_eq!(read(), added);

    // the first two change places, each with its comment and its keys as written
    change_rules(&file, RuleChange::Swap(0, 1)).unwrap();
    let swapped = "# o meu arquivo\n\
                   [tiling]\ngap = 4 # justo\n\n\
                   # o terminal\n[[tiling.rules]]\napp_id = { starts_with = \"term\" }\nworkspace = 2\n\n\
                   # a calculadora\n[[tiling.rules]]\napp_id = \"calc\" # exato\naction = \"float\"\n\n\
                   [[tiling.rules]]\napp_id = { regex = \"^x\" }\naction = \"ignore\"\n\n\
                   [frame]\nshadow = false\n";
    assert_eq!(read(), swapped);
    let ids: Vec<_> = written(&file)
        .into_iter()
        .map(|(draft, _)| draft.app_id.unwrap().1)
        .collect();
    assert_eq!(ids, ["term", "calc", "^x"]);

    // one changed: its comment above stays, the others as they were
    let new = RuleDraft {
        title: Some(("contains".to_owned(), "Calc".to_owned())),
        ..draft("equals", "calc2", RuleAction::Ignore)
    };
    change_rules(&file, RuleChange::Replace(1, new.clone())).unwrap();
    let replaced = swapped.replace(
        "app_id = \"calc\" # exato\naction = \"float\"\n",
        "app_id = \"calc2\"\ntitle = { contains = \"Calc\" }\naction = \"ignore\"\n",
    );
    assert_eq!(read(), replaced);
    assert_eq!(written(&file)[1], (new, None));

    // one Koema Comp would not take is not written, with its reason
    for (wrong, reason) in [
        (
            draft("regex", "(", RuleAction::Float),
            "app_id: a regex não é válida",
        ),
        (
            RuleDraft::default(),
            "uma regra precisa de app_id, de title ou dos dois",
        ),
        (
            RuleDraft {
                action: None,
                ..draft("equals", "a", RuleAction::Float)
            },
            "uma regra precisa de action, de workspace ou dos dois",
        ),
        (
            RuleDraft {
                workspace: Some(11),
                ..draft("equals", "a", RuleAction::Float)
            },
            "workspace: precisa ser um número inteiro de 1 a 10",
        ),
    ] {
        for change in [RuleChange::Add(wrong.clone()), RuleChange::Replace(0, wrong)] {
            assert_eq!(change_rules(&file, change).unwrap_err().reason, reason);
        }
    }
    assert_eq!(change_rules(&file, RuleChange::Remove(3)).unwrap_err().line, None);
    assert!(change_rules(&file, RuleChange::Swap(2, 3)).is_err());
    assert_eq!(read(), replaced);

    // taken out one by one: the last leaves no list, and the rest of the file as it was
    change_rules(&file, RuleChange::Remove(1)).unwrap();
    assert_eq!(
        read(),
        replaced.replace(
            "# a calculadora\n[[tiling.rules]]\napp_id = \"calc2\"\ntitle = { contains = \"Calc\" }\naction = \"ignore\"\n\n",
            ""
        )
    );
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    assert_eq!(written(&file), []);
    let text = read();
    assert!(
        text.starts_with("# o meu arquivo\n[tiling]\ngap = 4 # justo\n"),
        "{text}"
    );
    assert!(text.ends_with("[frame]\nshadow = false\n"), "{text}");
    assert!(!text.contains("rules"), "{text}");
    assert_eq!(load(&dir, &KoemaComp::default()).errors, vec![]);
}

/// The first rule of a file that begins with a comment, a file with no
/// `[tiling]`, `rules = []`, and a rule read and written again unchanged.
#[test]
fn the_rules_change_in_a_file_with_none_and_a_rule_written_again_is_the_same() {
    let dir = config_dir("tiling-change-first");
    let file = dir.join("koema-comp.toml");
    let one = draft("equals", "a", RuleAction::Float);
    change_rules(&file, RuleChange::Add(one.clone())).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text, "[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n");

    std::fs::write(&file, "[frame]\nshadow = false\n\n[tiling]\nrules = []\n").unwrap();
    change_rules(&file, RuleChange::Add(one.clone())).unwrap();
    assert_eq!(written(&file), [(one.clone(), None)]);
    assert_eq!(load(&dir, &KoemaComp::default()).errors, vec![]);

    // the file's first comment is the first rule's: it goes with it
    let start = "# as regras\n[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n\n\
                 [[tiling.rules]]\napp_id = \"b\"\naction = \"ignore\"\n";
    std::fs::write(&file, start).unwrap();
    change_rules(&file, RuleChange::Swap(0, 1)).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[[tiling.rules]]\napp_id = \"b\"\naction = \"ignore\"\n\n\
         # as regras\n[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n"
    );

    // the first rule out: the comment right above it goes with it, the file's first lines, a
    // blank line apart, stay
    let start = "# o meu arquivo\n# de regras\n\n# a primeira\n[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n\n\
                 # a segunda\n[[tiling.rules]]\napp_id = \"b\"\naction = \"ignore\"\n";
    std::fs::write(&file, start).unwrap();
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# o meu arquivo\n# de regras\n\n# a segunda\n[[tiling.rules]]\napp_id = \"b\"\naction = \"ignore\"\n"
    );
    // and the only rule out
    change_rules(&file, RuleChange::Remove(0)).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# o meu arquivo\n# de regras\n\n"
    );

    // every form a rule takes, written again as read: the same rules in force
    let every = "[[tiling.rules]]\napp_id = \"a\"\naction = \"float\"\n\
                 [[tiling.rules]]\napp_id = { equals = \"e\" }\nworkspace = 1\n\
                 [[tiling.rules]]\napp_id = { starts_with = \"s\" }\ntitle = { ends_with = \"e\" }\naction = \"ignore\"\n\
                 [[tiling.rules]]\ntitle = { contains = \"c\" }\naction = \"float\"\nworkspace = 10\n\
                 [[tiling.rules]]\ntitle = { regex = \"^r.*$\" }\naction = \"ignore\"\n";
    std::fs::write(&file, every).unwrap();
    let before = load(&dir, &KoemaComp::default()).config.tiling.rules;
    assert_eq!(before.len(), 5);
    for (index, (draft, error)) in written(&file).into_iter().enumerate() {
        assert_eq!(error, None);
        change_rules(&file, RuleChange::Replace(index, draft)).unwrap();
    }
    assert_eq!(load(&dir, &KoemaComp::default()).config.tiling.rules, before);
}
