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
    for text in ["escuro", "ESCURO", "Escúro", "claro ou"] {
        assert_eq!(names(text), ["Claro ou escuro"], "typed {text:?}");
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
        ["Áreas de Trabalho ao começar", "Como a imagem ocupa a tela"]
    );
    for text in ["painéis", "PAINEIS"] {
        assert_eq!(
            names(text),
            ["Força do Desfoque", "Claro ou escuro"],
            "typed {text:?}"
        );
    }
    assert_eq!(names("moldura"), ["Claro ou escuro"]);
    // the Ilha's, by what its one option covers
    // ("largura" alone finds the Tiling's border too)
    for text in ["largura zona", "zona", "letras do titulo", "widgets ordem"] {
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
            on("animations", "Animações ligadas"),
            on("animations", "Duração das animações"),
            // its description says the animations of the apps go too
            on("acessibilidade", "Menos movimento"),
        ]
    );
    assert_eq!(
        found("minimizar"),
        [
            on("animations", "Animações ligadas"),
            on("animations", "Animação de minimizar")
        ]
    );
    assert_eq!(found("duracao"), [on("animations", "Duração das animações")]);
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
