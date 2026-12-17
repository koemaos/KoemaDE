//! The catalogue and the search as plain models: a made-up catalogue written to a folder of the
//! test, never the machine's own.

mod fixture;

use std::path::PathBuf;

use koema_loja::{
    catalog::{self, Block, Error},
    same_package,
    search::Index,
};

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-models-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read(name: &str, options: &fixture::Options, languages: &[&str]) -> catalog::Catalog {
    let dir = folder(name);
    fixture::write(&dir, options);
    let languages: Vec<String> = languages.iter().map(|l| l.to_string()).collect();
    catalog::read(&dir, &languages).unwrap()
}

#[test]
fn the_catalogue_has_the_sixty_apps_by_name_with_their_icons_and_what_the_file_says() {
    let catalog = read("sixty", &fixture::Options::default(), &["pt_BR", "pt"]);
    assert_eq!(catalog.apps.len(), 60);
    let names: Vec<&str> = catalog.apps.iter().map(|a| a.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_by_key(|n| koema_loja::search::fold(n));
    assert_eq!(names, sorted);
    let app = catalog.apps.iter().find(|a| a.name == "Cantiga").unwrap();
    assert_eq!(app.id, "cantiga.desktop");
    assert_eq!(app.package, "cantiga");
    assert_eq!(app.summary, "Toca a sua música");
    assert_eq!(app.categories, ["AudioVideo"]);
    assert_eq!(app.keywords, ["música", "player", "mp3"]);
    assert_eq!(app.license.as_deref(), Some("GPL-3.0+"));
    assert_eq!(app.homepage.as_deref(), Some("https://cantiga.invalid/"));
    assert_eq!(app.developer.as_deref(), Some("Oficina Cantiga"));
    assert_eq!(app.screenshots.len(), 2);
    assert_eq!(app.releases[0].version, "2.1.0");
    assert_eq!(app.releases[0].notes.len(), 2);
    assert!(matches!(app.releases[0].notes[0], Block::Item(_)));
    assert_eq!(app.rating.as_ref().unwrap().levels, [("violence-cartoon".to_owned(), "mild".to_owned())]);
    assert!(app.icon.as_ref().unwrap().is_file());
    // what the file lacks stays empty: said so, never guessed
    let none = catalog.apps.iter().find(|a| a.name == "Paleta").unwrap();
    assert_eq!((none.license.clone(), none.screenshots.len()), (None, 0));
    // three components of one package
    let office = catalog.apps.iter().find(|a| a.name == "Planilhando").unwrap();
    let mut same: Vec<&str> = same_package(&catalog.apps, office).iter().map(|a| a.name.as_str()).collect();
    same.sort();
    assert_eq!(same, ["Apresenta", "Texto Livre"]);
}

#[test]
fn the_first_name_may_be_a_translated_one_and_the_language_chooses() {
    // `Cantiga` is the first of the table: its first two names are Afrikaans and Arabic
    let pt = read("lang-pt", &fixture::Options::default(), &["pt_BR", "pt"]);
    assert!(pt.apps.iter().any(|a| a.name == "Cantiga"));
    let af = read("lang-af", &fixture::Options::default(), &["af"]);
    assert!(af.apps.iter().any(|a| a.name == "Cantiga af"), "the language asked for is chosen");
    // English is behind: its own text where there is one, the unlabelled one where not
    let fr = read("lang-fr", &fixture::Options::default(), &["fr"]);
    assert!(fr.apps.iter().any(|a| a.name == "Cantiga"));
    let en = read("lang-en", &fixture::Options::default(), &["en"]);
    assert!(en.apps.iter().any(|a| a.summary == "About cantiga (English)"));
}

#[test]
fn nothing_of_a_text_is_markup_a_link_or_an_image() {
    let catalog = read("markup", &fixture::Options { trap_port: Some(9), ..Default::default() }, &["pt_BR"]);
    let trap = catalog.apps.iter().find(|a| a.id == "armadilha-http.desktop").unwrap();
    assert_eq!(trap.summary, "Uma captura pela porta aberta");
    assert_eq!(trap.description, [Block::Paragraph("Veja este link e negrito aqui.".to_owned())]);
    for app in &catalog.apps {
        for text in [&app.name, &app.summary] {
            assert!(!text.contains('<') && !text.contains('>'), "{text}");
        }
    }
}

#[test]
fn texts_are_bounded_and_plain() {
    let long = "palavra ".repeat(1000);
    let cut = catalog::plain(&long, catalog::MAX_BLOCK);
    assert_eq!(cut.chars().count(), catalog::MAX_BLOCK);
    assert!(cut.ends_with('…'));
    assert_eq!(catalog::plain("a \n\t b\u{7}c", 50), "a bc");
}

#[test]
fn a_folder_without_a_catalogue_or_with_a_broken_one_says_so() {
    let dir = folder("empty");
    assert_eq!(catalog::read(&dir, &[]).unwrap_err(), Error::Missing);
    std::fs::create_dir_all(dir.join("xml")).unwrap();
    assert_eq!(catalog::read(&dir, &[]).unwrap_err(), Error::Missing);
    std::fs::write(dir.join("xml/a.xml.gz"), "not a gzip").unwrap();
    assert!(matches!(catalog::read(&dir, &[]).unwrap_err(), Error::Unreadable(_)));
}

fn first(index: &Index, catalog: &catalog::Catalog, query: &str) -> Vec<String> {
    index.search(query).iter().take(3).map(|hit| catalog.apps[hit.app].name.clone()).collect()
}

#[test]
fn the_search_ignores_case_and_accents_and_forgives_a_few_letters() {
    let catalog = read("search", &fixture::Options::default(), &["pt_BR", "pt"]);
    let index = Index::new(&catalog.apps);
    for query in ["cantiga", "CANTIGA", "cântiga", "cantga", "cantigaa", "catniga"] {
        assert_eq!(first(&index, &catalog, query)[0], "Cantiga", "{query}");
    }
    // two wrong letters in a long word, one in a short one
    assert_eq!(first(&index, &catalog, "modelajem pedrra")[0], "Modelagem Pedra");
    assert_eq!(first(&index, &catalog, "estudio")[0], "Estúdio Brisa");
    // a word of 3 letters is not forgiven: `cof` is a start of `cofre`, `cif` is nothing
    assert_eq!(first(&index, &catalog, "cof")[0], "Cofre");
    assert!(index.search("cif").is_empty());
    // every word has to be found
    assert_eq!(first(&index, &catalog, "fotolb aurora"), ["Fotolab Aurora"]);
    assert!(index.search("").is_empty() && index.search("   ").is_empty());
}

#[test]
fn the_name_comes_before_the_keyword_before_the_summary_before_the_description() {
    let catalog = read("order", &fixture::Options::default(), &["pt_BR", "pt"]);
    let index = Index::new(&catalog.apps);
    // `xadrez`: Tabuleiro's summary and keyword; `jogo` is in a keyword, `jogos` of nobody's name
    let by_name = first(&index, &catalog, "paleta");
    assert_eq!(by_name[0], "Paleta");
    let keyword = first(&index, &catalog, "senhas");
    assert_eq!(keyword[0], "Cofre");
    // `música` is Cantiga's keyword and in the summary of Estúdio Brisa ("Faz música..."):
    // the keyword comes first
    let music = first(&index, &catalog, "musica");
    assert_eq!(music[0], "Cantiga");
    assert!(music.contains(&"Estúdio Brisa".to_owned()));
    // the description: `perder tempo` is in every app's second paragraph
    assert!(index.search("perder tempo").len() >= 60);
}

#[test]
fn a_search_over_four_thousand_apps_is_fast_enough_to_run_at_each_key() {
    let catalog = read("speed", &fixture::Options::default(), &["pt_BR"]);
    // the sixty, a hundred times over
    let apps: Vec<_> = (0..70).flat_map(|_| catalog.apps.clone()).collect();
    assert!(apps.len() >= 4000);
    let index = Index::new(&apps);
    let start = std::time::Instant::now();
    for query in ["fotolb", "tabuleiro de xa", "modelajem pedrra", "a", "contas"] {
        index.search(query);
    }
    let each = start.elapsed() / 5;
    eprintln!("a search over {} apps: {each:?}", apps.len());
    // generous for a debug build on a loaded machine; a release build is a few milliseconds
    assert!(each < std::time::Duration::from_millis(400), "{each:?}");
}

fn write_catalog(name: &str, files: &[(&str, String)]) -> PathBuf {
    let dir = folder(name);
    for (file, text) in files {
        fixture::write_gz(&dir.join("xml").join(file), text);
    }
    dir
}

fn component(name: &str, description: &str) -> String {
    format!(
        "<components version=\"1.0\" origin=\"x\"><component type=\"desktop-application\"><id>a.desktop</id>\
         <name>{name}</name><summary>{name}</summary><description>{description}</description>\
         <pkgname>a</pkgname></component></components>"
    )
}

#[test]
fn a_hostile_catalogue_is_text_and_only_text() {
    let big = "palavra ".repeat(700_000);
    let dir = write_catalog(
        "hostile",
        &[
            // links that run code, a table, markup in a name, text of five megabytes, characters that
            // turn the direction or draw nothing, a reference to an entity that is not there
            (
                "a.xml.gz",
                component(
                    "Fo\u{202E}oba\u{200B}r &amp; &lt;b&gt;Co&#x301;&bogus;",
                    &format!(
                        "<p>veja <a href=\"javascript:alert(1)\">aqui</a></p><table><tr><td>cela</td></tr></table>\
                         <p>{big}</p><ul><li>um</li></ul>"
                    ),
                ),
            ),
            // a file that is not XML at all, and a second one cut in half
            ("b.xml.gz", "<<< not xml &&&".to_owned()),
            ("c.xml.gz", "<components><component type=\"desktop-application\"><id>c</id><name>Cort".to_owned()),
        ],
    );
    let catalog = catalog::read(&dir, &[]).unwrap();
    assert_eq!(catalog.apps.len(), 1, "the file that reads gives its apps whatever the others are");
    let app = &catalog.apps[0];
    // the direction and zero-width characters are gone; the markup written as text stays text
    assert_eq!(app.name, "Foobar & <b>Co\u{301}");
    assert_eq!(app.description[0], Block::Paragraph("veja aqui".to_owned()));
    // the text of five megabytes is cut, and so is the number of blocks
    assert!(app.description.iter().all(|block| block.text().chars().count() <= catalog::MAX_BLOCK));
    assert!(app.description.len() <= catalog::MAX_BLOCKS);
    assert!(app.description.iter().all(|block| !block.text().contains("cela")), "a table is no text of the description");
}

#[test]
fn a_catalogue_of_files_that_none_reads_is_unreadable() {
    let dir = write_catalog("none-reads", &[("b.xml.gz", "<<< not xml &&&".to_owned())]);
    assert!(matches!(catalog::read(&dir, &[]), Err(Error::Unreadable(_))));
}

#[test]
fn the_type_desktop_an_id_without_the_suffix_a_remote_icon_and_a_thumbnail() {
    let catalog = read("odd", &fixture::Options { trap_port: Some(9), ..Default::default() }, &[]);
    let app = catalog.apps.iter().find(|a| a.id == "sem-sufixo").expect("a component of the type desktop");
    // the cached icon, never the remote one; the picture of the source, never the thumbnail
    assert!(app.icon.as_ref().is_some_and(|icon| icon.is_file()));
    assert_eq!(app.screenshots, ["http://127.0.0.1:9/grande.png"]);
}

fn named(package: &str, category: &str) -> catalog::App {
    catalog::App {
        id: format!("{package}.desktop"),
        package: package.to_owned(),
        name: package.to_owned(),
        categories: vec![category.to_owned()],
        ..Default::default()
    }
}

#[test]
fn the_destaques_are_the_first_of_the_list_not_installed_and_the_rows_start_with_the_list() {
    let list: Vec<String> = ["p1", "p2", "p3", "p4", "p5"].map(String::from).to_vec();
    let apps: Vec<_> = ["a", "p5", "p2", "p1", "p4", "z", "p3"].iter().map(|p| named(p, "Game")).collect();
    let at = |names: &[&str]| -> Vec<usize> { names.iter().map(|n| apps.iter().position(|a| a.package == *n).unwrap()).collect() };
    let none_installed = |_: &catalog::App| false;
    assert_eq!(koema_loja::featured(&apps, &list, &none_installed, 3), at(&["p1", "p2", "p3"]));
    // an installed one is skipped while there are others; when fewer are left, they fill in
    let installed = |app: &catalog::App| app.package == "p1" || app.package == "p2";
    assert_eq!(koema_loja::featured(&apps, &list, &installed, 3), at(&["p3", "p4", "p5"]));
    let all_but_one = |app: &catalog::App| app.package != "p4";
    assert_eq!(koema_loja::featured(&apps, &list, &all_but_one, 3), at(&["p4", "p1", "p2"]));
    // none of the list in the catalogue: no section
    assert!(koema_loja::featured(&[named("x", "Game")], &list, &none_installed, 3).is_empty());
    // the row: the list's apps first, in its order, then the others by name
    assert_eq!(koema_loja::in_row(&apps, &list, "Game"), at(&["p1", "p2", "p3", "p4", "p5", "a", "z"]));
    assert!(koema_loja::in_row(&apps, &list, "Office").is_empty());
}

/// By hand, against a real catalogue folder (`KOEMA_LOJA_REAL`): every name of the project's list
/// is a package that has an app there.
#[test]
#[ignore = "by hand"]
fn every_package_of_the_list_of_destaques_has_an_app_in_the_real_catalogue() {
    let Some(dir) = std::env::var_os("KOEMA_LOJA_REAL") else { return };
    let catalog = catalog::read(std::path::Path::new(&dir), &catalog::session_languages()).unwrap();
    let missing: Vec<String> = koema_loja::destaques_list()
        .into_iter()
        .filter(|name| !catalog.apps.iter().any(|app| &app.package == name))
        .collect();
    assert!(missing.is_empty(), "no app in the catalogue for: {missing:?}");
}

/// By hand, against a real catalogue folder: how long it takes to read, to index and to search, and
/// that GTK opens its icons (JPEG XL in Arch's data).
#[test]
#[ignore = "by hand"]
fn measure_the_real_catalogue() {
    let Some(dir) = std::env::var_os("KOEMA_LOJA_REAL") else { return };
    let start = std::time::Instant::now();
    let catalog = catalog::read(std::path::Path::new(&dir), &catalog::session_languages()).unwrap();
    eprintln!("MEASURE read {} apps in {:?}", catalog.apps.len(), start.elapsed());
    let start = std::time::Instant::now();
    let index = Index::new(&catalog.apps);
    eprintln!("MEASURE index in {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let hits = index.search("libreofice wrter");
    eprintln!("MEASURE one search ({} hits) in {:?}", hits.len(), start.elapsed());
    let opened = catalog
        .apps
        .iter()
        .filter_map(|a| a.icon.as_ref())
        .take(50)
        .filter(|icon| gtk4::gdk::Texture::from_filename(icon).is_ok())
        .count();
    eprintln!("MEASURE {opened} of 50 icons opened as textures");
}

#[test]
fn the_menu_entry_is_the_one_the_file_names_and_never_a_path() {
    let one = |id: &str, launchable: &str| {
        format!(
            "<components version=\"1.0\" origin=\"x\"><component type=\"desktop-application\"><id>{id}</id>\
             <name>A</name><summary>A</summary><pkgname>a</pkgname>{launchable}</component></components>"
        )
    };
    for (id, launchable, wanted) in [
        ("org.videolan.vlc", "<launchable type=\"desktop-id\">vlc.desktop</launchable>", "vlc.desktop"),
        ("org.videolan.vlc", "", "org.videolan.vlc.desktop"),
        ("org.videolan.vlc", "<launchable type=\"service\">vlc.service</launchable>", "org.videolan.vlc.desktop"),
        ("org.videolan.vlc", "<launchable type=\"desktop-id\">../../etc/x.desktop</launchable>", "org.videolan.vlc.desktop"),
    ] {
        let dir = write_catalog(&format!("launchable-{wanted}-{}", launchable.len()), &[("a.xml.gz", one(id, launchable))]);
        let catalog = catalog::read(&dir, &["pt_BR".to_owned()]).unwrap();
        assert_eq!(catalog.apps[0].desktop_id(), wanted, "{launchable}");
    }
}

#[test]
fn a_flatpaks_build_group_is_not_asked_about_and_an_unknown_one_is_said_once() {
    let text = "[Application]\nname=a.b.C\nruntime=x/x86_64/1\ncommand=c\n\n[Build]\nbuilt-by=x\n\n[Instance]\ninstance-id=1\n\n[Mystery]\na=b\n";
    let lines = koema_loja::flatpak_source::permission_lines(&koema_flatpak::permissions::review(text));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("[Mystery]") && lines[0].matches("não reconhece").count() == 1, "{lines:?}");
}
