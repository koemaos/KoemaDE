//! The search over every page: what is typed goes in, the options found come out, each with
//! the page it leads to.

use std::path::PathBuf;

use koema_painel::{pages, pages_named, search};

/// The page and the name of each option found for `text`.
fn found(text: &str) -> Vec<(String, String)> {
    // a folder never made, so the tests running side by side share nothing: no file, the
    // defaults
    let pages = pages(&PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("widget-data-search-none"));
    search(&pages, text)
        .into_iter()
        .map(|(page, setting)| {
            let page = &pages[page];
            (page.id.to_owned(), page.settings[setting].name.clone())
        })
        .collect()
}

fn names(text: &str) -> Vec<String> {
    found(text).into_iter().map(|(_, name)| name).collect()
}

#[test]
fn an_option_is_found_by_its_name_whatever_the_case_and_accents() {
    // claro ou escuro is the Tema's, on the Temas page, not the Aparência's
    for text in ["escuro", "ESCURO", "Escúro", "claro ou"] {
        assert_eq!(
            found(text),
            [("themes".to_owned(), "Tema".to_owned())],
            "typed {text:?}"
        );
    }
    assert_eq!(
        found("papel"),
        [("appearance".to_owned(), "Imagem do papel de parede".to_owned())],
        "it leads to its page"
    );
}

#[test]
fn an_option_is_found_by_a_word_of_its_description() {
    assert_eq!(
        names("cada monitor"),
        [
            "Barras da Ilha",
            "Como a imagem ocupa a tela",
            "Áreas de Trabalho ao começar"
        ]
    );
    for text in ["painéis", "PAINEIS"] {
        assert_eq!(names(text), ["Tema", "Força do Desfoque"], "typed {text:?}");
    }
    assert_eq!(names("moldura"), ["Tema"]);
    // the Ilha's, by what its one option covers: the bars, their width and their monitors (the
    // Galeria's Widgets are no option of a file's key: the window finds them, and its test
    // reads them off the page; "largura" alone finds the Tiling's border too)
    for text in ["largura monitores", "mais de uma barra", "barra aparece"] {
        assert_eq!(
            found(text),
            [("island".to_owned(), "Barras da Ilha".to_owned())],
            "typed {text:?}"
        );
    }
}

#[test]
fn every_word_typed_must_be_found_in_any_order_and_options_come_in_the_pages_order() {
    assert_eq!(names("fundo cor"), ["Imagem do papel de parede", "Cor do fundo"]);
    assert_eq!(names("escuro fundo"), Vec::<String>::new());
}

/// Review, item 17: a page is found by its name too, Monitores among them, which has no option
/// of its own to find.
#[test]
fn a_page_is_found_by_its_name() {
    let pages = pages(&PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("widget-data-search-none"));
    let named = |text: &str| -> Vec<&str> {
        pages_named(&pages, text)
            .into_iter()
            .map(|p| pages[p].id)
            .collect()
    };
    assert_eq!(named("monitores"), ["monitors"]);
    assert_eq!(named("TECLADO"), ["keyboard"]);
    assert_eq!(named("barra tarefas"), ["taskbar"]);
    assert_eq!(named("ilha"), ["island"]);
    // the first page of the Sistema group, with no option of its own either
    assert_eq!(named("rede"), ["network"]);
    assert_eq!(named("bluetooth"), ["bluetooth"]);
    // The Impressoras page, found by a part of its name
    assert_eq!(named("impressora"), ["impressoras"]);
    assert_eq!(named("scanner"), Vec::<&str>::new());
    assert_eq!(named(""), Vec::<&str>::new());
}

/// The Animações page and its options, by their names and by what they
/// do.
#[test]
fn the_animations_and_the_effects_options_are_found() {
    let pages = pages(&PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("widget-data-search-none"));
    let named: Vec<_> = (pages_named(&pages, "animacoes").into_iter())
        .map(|p| pages[p].id)
        .collect();
    assert_eq!(named, ["animations"]);
    let on = |page: &str, name: &str| (page.to_owned(), name.to_owned());
    assert_eq!(
        found("animacoes"),
        [
            on("animations", "Nível das animações"),
            on("animations", "Velocidade das animações"),
            // its description says the animations of the apps go too
            on("acessibilidade", "Menos movimento"),
        ]
    );
    // the two keys of before the level are not there to find while the file does not have them
    assert_eq!(found("minimizar"), [on("animations", "Animação de minimizar")]);
    assert_eq!(found("duracao"), [on("animations", "Velocidade das animações")]);
    assert_eq!(found("quique"), [on("animations", "Nível das animações")]);
    assert_eq!(found("direcao da luz"), [on("effects", "Direção da luz")]);
    assert_eq!(
        found("sombra vidro"),
        [
            on("effects", "Qualidade dos efeitos"),
            on("effects", "Direção da luz")
        ]
    );
    assert_eq!(
        found("qualidade"),
        [
            on("effects", "Qualidade dos efeitos"),
            on("animations", "Animação de minimizar")
        ]
    );
}

#[test]
fn nothing_typed_or_nothing_alike_finds_nothing() {
    for text in ["", "   ", "scanner"] {
        assert_eq!(names(text), Vec::<String>::new(), "typed {text:?}");
    }
}

/// What the window and the model both ask: a text has every word typed, whatever the case and
/// the accents, and nothing typed finds nothing.
#[test]
fn a_query_finds_a_text_with_every_word_whatever_the_case_and_accents() {
    use koema_painel::Query;
    let query = Query::new("  LETRAS titulo ");
    assert!(query.finds("Letras do título"));
    assert!(query.finds("o título tem letras"));
    assert!(!query.finds("Letras do botão"));
    for nothing in ["", "   "] {
        assert!(Query::new(nothing).is_empty(), "typed {nothing:?}");
    }
    assert!(!Query::new("letras").is_empty());
}

/// A result found by its description alone says the part of the description that matched, for the
/// line under its place; one the name has every word of says nothing more.
#[test]
fn a_result_found_by_its_description_says_the_part_that_matched() {
    use koema_painel::{EXCERPT_LETTERS, Query};
    let about = "A velocidade de download e de upload da rede em uso, com gráfico.";
    assert!(about.chars().count() <= EXCERPT_LETTERS);
    // the name has the word: nothing to add, whatever the case
    assert_eq!(
        Query::new("VELOCIDADE").excerpt("Velocidade da rede", about),
        None
    );
    // a word of the description only: a short description is said whole, as it was written
    assert_eq!(
        Query::new("grafico")
            .excerpt("Velocidade da rede", about)
            .as_deref(),
        Some(about)
    );
    // some words in the name and the others in the description: the description's
    assert_eq!(
        Query::new("rede DOWNLOAD")
            .excerpt("Velocidade da rede", about)
            .as_deref(),
        Some(about)
    );
    // nothing typed, nothing said; nor what the description does not have either
    assert_eq!(Query::new("").excerpt("Nome", about), None);
    assert_eq!(Query::new("scanner").excerpt("Nome", about), None);
    // accents are no matter either way
    assert_eq!(
        Query::new("grafico")
            .excerpt("Nome", "Com GRÁFICO aqui")
            .as_deref(),
        Some("Com GRÁFICO aqui")
    );

    // a long description: the stretch around the first word that matched, in whole words, as long as
    // fits and no longer, with the cut said
    let words: Vec<String> = (0..30).map(|n| format!("palavra{n:02}")).collect();
    let long = words.join(" ");
    let said = Query::new("palavra17").excerpt("Nome", &long).unwrap();
    assert!(said.starts_with('…') && said.ends_with('…'), "{said}");
    let body = said.trim_matches('…');
    assert!(body.contains("palavra17"), "{said}");
    assert!(long.contains(body), "words as they are, in their order: {said}");
    assert!(body.chars().count() <= EXCERPT_LETTERS, "{said}");
    // one more word, on either side, would not fit
    let first = words
        .iter()
        .position(|word| body.starts_with(word.as_str()))
        .unwrap();
    let last = words
        .iter()
        .position(|word| body.ends_with(word.as_str()))
        .unwrap();
    for (from, to) in [(first - 1, last), (first, last + 1)] {
        let more = words[from..=to].join(" ");
        assert!(more.chars().count() > EXCERPT_LETTERS, "{said}");
    }
    // at the start or the end of the description the cut is said on the side that has one
    let at_start = Query::new("palavra00").excerpt("Nome", &long).unwrap();
    assert!(
        !at_start.starts_with('…') && at_start.ends_with('…'),
        "{at_start}"
    );
    let at_end = Query::new("palavra29").excerpt("Nome", &long).unwrap();
    assert!(at_end.starts_with('…') && !at_end.ends_with('…'), "{at_end}");
}

/// A result says where its line is as the page, then the section.
#[test]
fn the_place_of_a_line_is_its_page_and_its_section() {
    use koema_painel::place;
    assert_eq!(place("Aparência", Some("Texto")), "Aparência › Texto");
    // a section called as the page says nothing more, and a line with none has the page alone
    assert_eq!(place("Tiling", Some("Tiling")), "Tiling");
    assert_eq!(place("Tiling", None), "Tiling");
}

/// The options inside the gear of a Widget's row are named in one place, which the page and the
/// search both read: a type has them exactly when the model says it has options of its own.
#[test]
fn the_gear_options_of_a_widget_are_named_where_the_search_reads_them() {
    use koema_config::island::Widget;
    use koema_painel::island::{gallery, has_options};
    for widget in Widget::TYPES {
        let type_name = widget.type_name();
        let options = gallery::options_of(type_name);
        assert_eq!(
            !options.is_empty(),
            has_options(&widget),
            "{type_name}: options named exactly when it has a gear"
        );
        let mut keys: Vec<_> = options.iter().map(|option| option.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), options.len(), "{type_name}: one key for each option");
        for option in &options {
            assert!(!option.name.trim().is_empty(), "{type_name} {}", option.key);
        }
    }
}
