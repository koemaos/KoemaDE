//! The Menu Iniciar's search: the installed apps and what the user typed go in, the list the
//! Menu shows comes out.

use koema_shell::start_menu::{Entry, search};

fn entry(name: &str, generic_name: Option<&str>, keywords: &[&str]) -> Entry {
    Entry {
        id: format!("{name}.desktop"),
        name: name.into(),
        generic_name: generic_name.map(Into::into),
        keywords: keywords.iter().map(|k| k.to_string()).collect(),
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
