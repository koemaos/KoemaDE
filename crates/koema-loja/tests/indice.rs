//! `koema-loja --escrever-indice`: the made-up catalogue becomes the small index the Menu Iniciar
//! searches. The program is started with an empty environment and nothing but the test's own
//! folders: no window, no bus, no session.

#[allow(dead_code)]
mod fixture;

use std::{path::PathBuf, process::Command};

use koema_shell::loja_index;

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-indice-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(catalogue: &std::path::Path, cache: &std::path::Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_koema-loja"))
        .args(extra)
        .env_clear()
        .env("KOEMA_LOJA_CATALOGO", catalogue)
        .env("XDG_CACHE_HOME", cache)
        .env("HOME", cache)
        .env("LC_ALL", "pt_BR.UTF-8")
        .output()
        .expect("the program starts")
}

#[test]
fn the_index_has_what_the_menu_searches_and_is_current_for_this_catalogue_and_language() {
    let dir = folder("catalogo");
    let cache = folder("cache");
    fixture::write(&dir, &fixture::Options::default());
    let done = run(&dir, &cache, &["--escrever-indice"]);
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let file = cache.join("koema/loja/indice.tsv");
    let (header, records) = loja_index::read(&file).expect("an index");
    assert_eq!(records.len(), 60);
    assert_eq!(header.stamp, loja_index::stamp_of(&dir, None));
    // current for this catalogue; the language the program had is what it says
    assert_eq!(header.languages, "pt_BR,pt");
    assert!(loja_index::read_header(&file).is_some());
    let cantiga = records.iter().find(|r| r.id == "cantiga.desktop").expect("Cantiga");
    assert_eq!((cantiga.name.as_str(), cantiga.package.as_str()), ("Cantiga", "cantiga"));
    assert_eq!(cantiga.entry, "cantiga");
    assert!(!cantiga.words.is_empty() && cantiga.words.contains("cantiga") && !cantiga.flatpak);
    assert!(loja_index::valid_icon(&cantiga.icon) && dir.join(&cantiga.icon).is_file(), "{}", cantiga.icon);
    assert_eq!(cantiga.rating, Some(vec![("violence-cartoon".to_owned(), "mild".to_owned())]));
    // no half-written file is left beside it
    let left: Vec<_> = std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn without_a_catalogue_it_says_so_and_writes_nothing() {
    let cache = folder("sem-catalogo");
    let done = run(&folder("vazio"), &cache, &["--escrever-indice"]);
    assert!(!done.status.success());
    assert!(!cache.join("koema/loja/indice.tsv").exists());
}

/// An app of Flathub's catalogue with the ratings `levels` (none: no rating at all).
fn flat(id: &str, name: &str, levels: &[(&str, &str)]) -> String {
    let rating = if levels.is_empty() {
        String::new()
    } else {
        let attributes: String = levels.iter().map(|(k, v)| format!("<content_attribute id=\"{k}\">{v}</content_attribute>")).collect();
        format!("<content_rating type=\"oars-1.1\">{attributes}</content_rating>")
    };
    format!(
        "<component type=\"desktop-application\"><id>{id}</id><name>{name}</name><summary>Summary of {name}</summary>{rating}\
         <bundle type=\"flatpak\" runtime=\"org.x.Platform/x86_64/1\">app/{id}/x86_64/stable</bundle></component>"
    )
}

#[test]
fn flathubs_ages_are_in_the_index_but_never_in_what_the_menu_searches() {
    let dir = folder("com-flathub");
    let cache = folder("cache-com-flathub");
    let flathub = folder("flathub");
    fixture::write(&dir, &fixture::Options::default());
    let apps = [
        flat("com.play0ad.zeroad", "ZeroAD", &[("violence-realistic", "moderate"), ("sex-nudity", "none")]),
        flat("org.example.Sem", "Sem Nota", &[]),
        flat("org.example.Outro", "Outro", &[("language-profanity", "mild")]),
    ];
    let xml = format!("<?xml version=\"1.0\"?>\n<components version=\"0.8\" origin=\"flatpak\">\n{}\n</components>", apps.concat());
    fixture::write_gz(&flathub.join("appstream.xml.gz"), &xml);
    let done = Command::new(env!("CARGO_BIN_EXE_koema-loja"))
        .arg("--escrever-indice")
        .env_clear()
        .env("KOEMA_LOJA_CATALOGO", &dir)
        .env("KOEMA_LOJA_CATALOGO_FLATPAK", &flathub)
        .env("XDG_CACHE_HOME", &cache)
        .env("HOME", &cache)
        .env("LC_ALL", "pt_BR.UTF-8")
        .output()
        .expect("the program starts");
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let file = cache.join("koema/loja/indice.tsv");
    let (header, records, ages) = loja_index::read_with_ages(&file).expect("an index");
    // the Menu's search has what it had: Flathub adds no result
    assert_eq!(records.len(), 60);
    assert!(records.iter().all(|r| !r.id.contains("zeroad")));
    assert_eq!(loja_index::read(&file).unwrap().1.len(), 60);
    // the ages of the rated ones only, by Flatpak id; both catalogues are in what makes it stale
    let mut ids: Vec<_> = ages.iter().map(|a| a.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["com.play0ad.zeroad", "org.example.Outro"]);
    let zero = ages.iter().find(|a| a.id == "com.play0ad.zeroad").unwrap();
    assert_eq!(zero.levels, [("violence-realistic".to_owned(), "moderate".to_owned()), ("sex-nudity".to_owned(), "none".to_owned())]);
    assert_eq!(header.stamp, loja_index::stamp_of(&dir, Some(&flathub)));
    assert_ne!(header.stamp, loja_index::stamp_of(&dir, None));
    // Flathub's file written again (not older than a second ago, but another second) makes it another stamp
    let when = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    std::fs::File::options().write(true).open(flathub.join("appstream.xml.gz")).unwrap().set_modified(when).unwrap();
    assert_ne!(header.stamp, loja_index::stamp_of(&dir, Some(&flathub)));
}
