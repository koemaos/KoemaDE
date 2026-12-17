//! The Menu Iniciar's search: the installed apps and what the user typed go in, the list the
//! Menu shows comes out.

use koema_shell::start_menu::{Entry, search};

fn entry(name: &str, generic_name: Option<&str>, keywords: &[&str]) -> Entry {
    Entry {
        id: format!("{name}.desktop"),
        name: name.into(),
        generic_name: generic_name.map(Into::into),
        keywords: keywords.iter().map(|k| k.to_string()).collect(),
        description: None,
    }
}

fn names<'a>(found: &[&'a Entry]) -> Vec<&'a str> {
    found.iter().map(|e| e.name.as_str()).collect()
}

fn installed() -> Vec<Entry> {
    vec![
        entry("Firefox", Some("Navegador Web"), &["internet", "web"]),
        entry("Configurações do Sistema", None, &["preferências", "ajustes"]),
        entry(
            "Arquivos",
            Some("Gerenciador de arquivos"),
            &["pastas", "explorador"],
        ),
        entry(
            "Konsole",
            Some("Terminal"),
            &["shell", "prompt", "linha de comando"],
        ),
        entry("Écran", None, &[]),
        entry("ark", Some("Compactador"), &["zip"]),
    ]
}

#[test]
fn with_nothing_typed_every_app_shows_by_name_ignoring_case_and_accents() {
    let apps = installed();
    for text in ["", "   "] {
        assert_eq!(
            names(&search(&apps, text)),
            [
                "ark",
                "Arquivos",
                "Configurações do Sistema",
                "Écran",
                "Firefox",
                "Konsole"
            ],
            "typed {text:?}"
        );
    }
}

#[test]
fn case_and_accents_do_not_matter_in_what_is_typed_nor_in_the_app() {
    let apps = installed();
    for text in ["configuracoes", "CONFIGURAÇÕES", "Configurações", "cOnFiGuRaCoEs"] {
        assert_eq!(
            names(&search(&apps, text)),
            ["Configurações do Sistema"],
            "typed {text:?}"
        );
    }
    assert_eq!(names(&search(&apps, "ecran")), ["Écran"]);
    assert_eq!(
        names(&search(&apps, "PREFERENCIAS")),
        ["Configurações do Sistema"]
    );
}

#[test]
fn the_generic_name_and_the_keywords_find_an_app() {
    let apps = installed();
    assert_eq!(names(&search(&apps, "navegador")), ["Firefox"]);
    assert_eq!(names(&search(&apps, "terminal")), ["Konsole"]);
    assert_eq!(names(&search(&apps, "linha de comando")), ["Konsole"]);
    assert_eq!(names(&search(&apps, "zip")), ["ark"]);
    assert!(search(&apps, "planilha").is_empty(), "nothing found");
}

#[test]
fn a_match_at_the_start_of_a_word_comes_before_one_inside_a_word() {
    let apps = vec![
        entry("Reprodutor de Música", None, &[]),
        entry("Editor de Partituras", None, &["música"]),
        entry("Amusica", None, &[]),
        entry("Músicas Antigas", None, &[]),
    ];
    assert_eq!(
        names(&search(&apps, "mus")),
        [
            // at a word's start, in the name, by name
            "Músicas Antigas",
            "Reprodutor de Música",
            // at a word's start, in a keyword
            "Editor de Partituras",
            // inside a word
            "Amusica",
        ]
    );
}

#[test]
fn a_keyword_at_a_words_start_comes_before_a_name_matched_inside_a_word() {
    let apps = vec![
        entry("Gerenciador de Tarefas", None, &["processos"]),
        entry("Firefox", Some("Navegador Web"), &["web"]),
        entry("Cobweb", None, &[]),
    ];
    assert_eq!(names(&search(&apps, "web")), ["Firefox", "Cobweb"]);
}

#[test]
fn of_two_matches_alike_the_name_comes_before_the_generic_name_then_the_keywords() {
    let apps = vec![
        entry("Arquivo Morto", None, &[]),
        entry("Pastas", Some("Arquivos"), &[]),
        entry("Dolphin", None, &["arquivos"]),
        entry("Arca", None, &[]),
    ];
    assert_eq!(
        names(&search(&apps, "arq")),
        ["Arquivo Morto", "Pastas", "Dolphin"],
        "Arca does not match"
    );
    assert_eq!(
        names(&search(&apps, "ar")),
        ["Arca", "Arquivo Morto", "Pastas", "Dolphin"],
        "the names by name"
    );
}

#[test]
fn each_word_typed_is_found_in_any_order_and_any_field() {
    let mut apps = installed();
    apps.push(entry("Editor de Texto", None, &[]));
    assert_eq!(names(&search(&apps, "editor texto")), ["Editor de Texto"]);
    for text in ["  do sistema ", "sistema   do", "sis conf"] {
        assert_eq!(
            names(&search(&apps, text)),
            ["Configurações do Sistema"],
            "{text:?}"
        );
    }
    assert_eq!(
        names(&search(&apps, "firefox navegador")),
        ["Firefox"],
        "name and generic name"
    );
    assert_eq!(
        names(&search(&apps, "comando shell")),
        ["Konsole"],
        "two keywords"
    );
    assert!(
        search(&apps, "firefox planilha").is_empty(),
        "every word must be found"
    );
}

#[test]
fn an_app_counts_as_its_worst_matched_word() {
    let apps = vec![
        entry("Tocador", None, &["vídeo"]),
        entry("Tocador de Vídeo", None, &[]),
    ];
    assert_eq!(
        names(&search(&apps, "toc vid")),
        ["Tocador de Vídeo", "Tocador"],
        "both words in the name before one in a keyword"
    );
}

// ---- what the app file says the app is also finds it, after everything else ----

fn described(name: &str, description: &str) -> Entry {
    Entry {
        description: Some(description.into()),
        ..entry(name, None, &[])
    }
}

/// Invented apps whose names say nothing of what they do.
fn described_apps() -> Vec<Entry> {
    vec![
        described("Estúdio Sonoro", "Grave e edite áudio"),
        described("Pomar", "Planeje o plantio de árvores frutíferas"),
        Entry {
            generic_name: Some("Gravador de tela".into()),
            ..described("Capturador", "Registre o que acontece na tela")
        },
    ]
}

#[test]
fn the_description_finds_an_app_ignoring_case_and_accents() {
    let apps = described_apps();
    assert_eq!(names(&search(&apps, "AUDIO")), ["Estúdio Sonoro"]);
    assert_eq!(names(&search(&apps, "frutiferas")), ["Pomar"]);
    assert_eq!(names(&search(&apps, "edite")), ["Estúdio Sonoro"]);
    assert!(search(&apps, "planilha").is_empty(), "nothing says planilha");
}

#[test]
fn an_app_found_by_its_name_comes_before_one_found_only_by_its_description() {
    let apps = vec![
        // the description has the word at its start; the app's name has it only inside a word
        described("Estúdio Sonoro", "Grave e edite áudio"),
        entry("Regravador", None, &[]),
        // a keyword inside a word, and the generic name at a word's start
        entry("Cabo", None, &["engravado"]),
        entry("Capturador", Some("Gravador de tela"), &[]),
        // the same app by name and by description: counted by its name
        described("Gravação", "Grave tudo"),
    ];
    assert_eq!(
        names(&search(&apps, "grav")),
        [
            // the name at a word's start
            "Gravação",
            // the generic name at a word's start
            "Capturador",
            // the name, a keyword inside a word
            "Regravador",
            "Cabo",
            // only the description, though at a word's start
            "Estúdio Sonoro",
        ]
    );
}

#[test]
fn among_the_apps_found_by_description_the_word_at_the_start_comes_first_then_the_name() {
    let apps = vec![
        described("Zebra", "Veja o desempenho"),
        described("Beta", "Teste o desempenho"),
        described("Alfa", "O superdesempenho"),
    ];
    assert_eq!(names(&search(&apps, "desemp")), ["Beta", "Zebra", "Alfa"]);
}

#[test]
fn each_word_may_be_in_the_name_or_in_the_description_and_the_worst_one_counts() {
    let apps = vec![
        described("Estúdio Sonoro", "Grave e edite áudio"),
        described("Edição de Áudio", "Corte trechos"),
        described("Edite Tudo", "Ajuste o volume"),
    ];
    assert_eq!(
        names(&search(&apps, "edi audio")),
        // both words in the name, then both in the description
        ["Edição de Áudio", "Estúdio Sonoro"],
        "Edite Tudo has no áudio anywhere"
    );
    assert_eq!(names(&search(&apps, "sonoro grave")), ["Estúdio Sonoro"]);
}

#[test]
fn a_word_of_less_than_three_letters_is_not_looked_for_in_the_description() {
    let apps = described_apps();
    // "ed" and "au" are pieces of "edite" and "áudio", and of nothing else
    assert!(search(&apps, "ed").is_empty());
    assert!(search(&apps, "au").is_empty());
    assert_eq!(names(&search(&apps, "edi")), ["Estúdio Sonoro"]);
    assert_eq!(names(&search(&apps, "aud")), ["Estúdio Sonoro"]);
    // a short word still finds by the name, and by what is not the description
    assert_eq!(names(&search(&apps, "ud")), ["Estúdio Sonoro"], "in the name");
    assert_eq!(names(&search(&apps, "gr")), ["Capturador"], "in the generic name");
    // each word on its own: a long one in the description and a short one in the name
    assert_eq!(names(&search(&apps, "grave so")), ["Estúdio Sonoro"]);
    assert!(search(&apps, "grave au").is_empty(), "'au' is not in the name");
    // letters, not bytes: "áu" is two letters of three bytes, "áud" three
    assert!(search(&apps, "áu").is_empty());
    assert_eq!(names(&search(&apps, "áud")), ["Estúdio Sonoro"]);
}

#[test]
fn the_description_changes_nothing_with_nothing_typed() {
    let apps = described_apps();
    assert_eq!(
        names(&search(&apps, "")),
        ["Capturador", "Estúdio Sonoro", "Pomar"]
    );
    assert_eq!(names(&search(&apps, " ")), names(&search(&apps, "")));
}

// ---- the Menu's shape: pinned apps, letters, what it shows, where it goes ----

use koema_shell::start_menu::{Escape, Shown, by_letter, escape, initial, pinned_apps, shown};

fn ids(found: &[&Entry]) -> Vec<String> {
    found.iter().map(|e| e.id.clone()).collect()
}

#[test]
fn the_pinned_apps_come_in_the_order_of_the_ids_and_the_ones_not_installed_are_left_out() {
    let apps = installed();
    let wanted: Vec<String> = [
        "Konsole.desktop",
        "Gimp.desktop",
        "Firefox.desktop",
        "Konsole.desktop",
    ]
    .map(String::from)
    .into();
    assert_eq!(
        names(&pinned_apps(&apps, &wanted)),
        ["Konsole", "Firefox"],
        "Gimp is not installed, and an id listed twice is shown once"
    );
    assert!(pinned_apps(&apps, &[]).is_empty());
}

#[test]
fn every_app_is_listed_by_letter_with_accents_and_case_ignored_and_the_odd_ones_first() {
    let mut apps = installed();
    apps.push(entry("7-Zip", None, &[]));
    apps.push(entry("_privado", None, &[]));
    apps.push(entry("Éder", None, &[]));
    apps.push(entry("Arca", None, &[]));
    let letters: Vec<(String, Vec<&str>)> = by_letter(&apps)
        .into_iter()
        .map(|(letter, found)| (letter, names(&found)))
        .collect();
    assert_eq!(
        letters,
        [
            ("#".to_owned(), vec!["7-Zip", "_privado"]),
            ("A".to_owned(), vec!["Arca", "ark", "Arquivos"]),
            ("C".to_owned(), vec!["Configurações do Sistema"]),
            ("E".to_owned(), vec!["Écran", "Éder"]),
            ("F".to_owned(), vec!["Firefox"]),
            ("K".to_owned(), vec!["Konsole"]),
        ],
        "É is under E, symbols and digits under #, and each letter by name"
    );
}

#[test]
fn what_the_menu_shows_follows_what_is_typed() {
    let apps = installed();
    assert_eq!(shown(&apps, ""), Shown::Browse);
    assert_eq!(shown(&apps, "   "), Shown::Browse, "spaces are nothing typed");
    match shown(&apps, "term") {
        Shown::Found(found) => assert_eq!(names(&found), ["Konsole"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(shown(&apps, "planilha"), Shown::NothingFound);
}

#[test]
fn esc_empties_the_search_and_with_it_empty_closes_the_menu() {
    assert_eq!(escape("fire"), Escape::Clear);
    assert_eq!(escape(" "), Escape::Clear, "even spaces are cleared first");
    assert_eq!(escape(""), Escape::Close);
}

#[test]
fn the_avatar_without_a_photo_is_the_first_letter_of_the_name() {
    assert_eq!(initial("maria Exemplo"), "M");
    assert_eq!(initial("  érica"), "É");
    assert_eq!(initial("42"), "4");
    assert_eq!(initial(""), "?");
    assert_eq!(initial("--"), "?");
}

#[test]
fn a_result_shows_the_short_description_when_the_app_has_one() {
    let apps = vec![
        described("Firefox", "Navegue na internet"),
        entry("Konsole", None, &[]),
    ];
    let found = search(&apps, "");
    assert_eq!(
        found.iter().map(|e| e.description.as_deref()).collect::<Vec<_>>(),
        [Some("Navegue na internet"), None]
    );
    assert_eq!(ids(&found), ["Firefox.desktop", "Konsole.desktop"]);
}

// ---- where the Menu goes ----

use koema_shell::start_menu::{cell_width, left_margin, max_height, snap, width};

#[test]
fn the_menu_is_648_wide_and_narrower_by_24_on_a_narrow_monitor() {
    assert_eq!(width(1920), 648);
    assert_eq!(width(1280), 648);
    assert_eq!(width(672), 648, "24 spare on a 672 monitor");
    assert_eq!(width(640), 616, "the monitor's width less 24");
    assert_eq!(width(320), 296);
}

#[test]
fn the_menu_is_centred_on_the_monitor_or_12_from_the_left_edge_with_the_bar_at_the_left() {
    assert_eq!(left_margin(1280, 648, false), 316);
    assert_eq!(left_margin(1920, 648, false), 636);
    assert_eq!(left_margin(1280, 648, true), 12);
    assert_eq!(
        left_margin(640, 616, false),
        12,
        "a narrow monitor is the same either way"
    );
    assert_eq!(left_margin(640, 616, true), 12);
}

#[test]
fn the_menu_is_at_most_720_high_and_leaves_the_bar_the_gap_the_top_margin_and_the_ilha() {
    assert_eq!(max_height(2160, 48, 48), 720);
    assert_eq!(max_height(1080, 48, 48), 720);
    // the gap above the bar, 12 at the top and what the bars of the Ilha take
    assert_eq!(max_height(720, 48, 48), 720 - 48 - 12 - 12 - 48);
    assert_eq!(
        max_height(720, 48, 0),
        720 - 48 - 12 - 12,
        "no Ilha, no room kept for it"
    );
    // two bars, or a taller one (large text): what they really take
    assert_eq!(max_height(720, 48, 2 * 48), 720 - 48 - 12 - 12 - 96);
    assert_eq!(max_height(720, 48, 8 + 62), 720 - 48 - 12 - 12 - 70);
}

#[test]
fn six_cells_fill_the_menus_width_inside_its_padding() {
    assert_eq!(cell_width(648), 104);
    assert_eq!(cell_width(616), 98);
}

#[test]
fn the_list_ends_at_the_bottom_of_a_row_so_that_none_is_cut_in_half() {
    let bottoms = [100, 140, 180, 220, 260];
    assert_eq!(snap(&bottoms, 200), 180, "the last row that fits whole");
    assert_eq!(snap(&bottoms, 260), 260);
    assert_eq!(snap(&bottoms, 900), 260, "everything fits: nothing to cut");
    assert_eq!(snap(&bottoms, 99), 99, "not even the first fits: the room itself");
    assert_eq!(snap(&[], 120), 120);
}
