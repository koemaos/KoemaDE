//! The Temas page: `shell.toml`, `appearance.toml` and the files in `themes/` go in, the list of
//! Temas with a sample or an error each comes out.

use koema_painel::{Control, Page, ThemeChoice, themes};
use koema_shell::theme;

use super::config_dir;

fn choices(page: &Page) -> &[ThemeChoice] {
    match &page.settings[0].control {
        Control::Themes { choices, .. } => choices,
        other => panic!("{other:?}"),
    }
}

fn names(page: &Page) -> Vec<(&str, Option<&str>)> {
    choices(page)
        .iter()
        .map(|choice| (choice.name.as_str(), choice.value.as_deref()))
        .collect()
}

#[test]
fn the_list_is_automatico_the_builtins_then_the_users_temas_each_with_a_sample_or_its_error() {
    let dir = config_dir("themes-list");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(dir.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n").unwrap();
    std::fs::write(
        dir.join("themes/broken.css"),
        ".taskbar {\n  color: notacolor;\n}\n",
    )
    .unwrap();
    let page = themes::page(&dir);
    assert_eq!((page.id, page.name.as_str()), ("themes", "Temas"));
    assert_eq!(page.group, "Koema Shell");
    assert_eq!(page.settings.len(), 1);
    assert_eq!(page.settings[0].file, "shell.toml");
    assert_eq!(page.settings[0].path, ["theme"]);
    assert!(!page.settings[0].written, "Automático: no key");
    assert_eq!(
        names(&page),
        [
            ("Automático", None),
            ("Koema Escuro", Some("Koema Escuro")),
            ("Koema Claro", Some("Koema Claro")),
            ("broken.css", Some("broken.css")),
            ("mine.css", Some("mine.css")),
        ]
    );
    let choices = choices(&page);
    // Automático in escuro, the default: Koema Escuro's sample
    assert_eq!(choices[0].tema, Ok(theme::read(&dir, "Koema Escuro").unwrap()));
    assert_eq!(choices[2].tema, Ok(theme::read(&dir, "Koema Claro").unwrap()));
    assert_eq!(
        choices[4].tema.as_ref().unwrap().css,
        ".taskbar { min-height: 40px; }\n"
    );
    let error = choices[3].tema.as_ref().unwrap_err();
    assert!(error.starts_with("linha 2: "), "{error}");
    assert!(error.contains("notacolor"), "{error}");
}

#[test]
fn automatico_samples_the_builtin_of_light_or_dark() {
    let dir = config_dir("themes-light");
    std::fs::write(dir.join("appearance.toml"), "color_scheme = \"light\"\n").unwrap();
    let page = themes::page(&dir);
    assert_eq!(
        choices(&page)[0].tema,
        Ok(theme::read(&dir, "Koema Claro").unwrap())
    );
}

#[test]
fn a_chosen_tema_not_in_the_folder_is_listed_chosen_with_its_error() {
    let dir = config_dir("themes-gone");
    std::fs::write(dir.join("shell.toml"), "theme = \"gone.css\"\n").unwrap();
    let page = themes::page(&dir);
    assert!(page.settings[0].written);
    assert_eq!(page.settings[0].value.as_str(), Some("gone.css"));
    let last = choices(&page).last().unwrap();
    assert_eq!(last.value.as_deref(), Some("gone.css"));
    assert!(
        last.tema.as_ref().unwrap_err().contains("não existe"),
        "{:?}",
        last.tema
    );
    // and its preview says why the bar keeps the Tema it had
    assert!(page.preview.unwrap().tema.is_err());
}

#[test]
fn the_folder_to_open_is_the_users_temas() {
    let dir = config_dir("themes-folder");
    let page = themes::page(&dir);
    match &page.settings[0].control {
        Control::Themes { folder, .. } => assert_eq!(folder, &dir.join("themes")),
        other => panic!("{other:?}"),
    }
}
