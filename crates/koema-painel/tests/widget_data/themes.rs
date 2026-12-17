//! The Temas page: `shell.toml` and the files in `themes/` go in, the list of Temas with a sample
//! or an error each comes out, and what the page says about claro ou escuro.

use koema_painel::{Control, Page, ThemeChoice, themes};
use koema_shell::theme;

use super::config_dir;

fn choices(page: &Page) -> &[ThemeChoice] {
    match &page.settings[0].control {
        Control::Themes { choices, .. } => choices,
        other => panic!("{other:?}"),
    }
}

fn names(page: &Page) -> Vec<(&str, &str)> {
    choices(page)
        .iter()
        .map(|choice| (choice.name.as_str(), choice.value.as_str()))
        .collect()
}

#[test]
fn the_list_is_the_builtins_then_the_users_temas_each_with_a_sample_or_its_error() {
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
    assert_eq!(page.group, "Personalização");
    assert_eq!(page.settings.len(), 1);
    assert_eq!(page.settings[0].file, "shell.toml");
    assert_eq!(page.settings[0].path, ["theme"]);
    assert!(!page.settings[0].written, "no key: the first Tema, the default");
    assert_eq!(
        names(&page),
        [
            ("Koema Escuro", "Koema Escuro"),
            ("Koema Claro", "Koema Claro"),
            ("broken.css", "broken.css"),
            ("mine.css", "mine.css"),
        ],
        "no Automático: the Tema is the one control of claro ou escuro"
    );
    let choices = choices(&page);
    assert_eq!(choices[0].tema, Ok(theme::read(&dir, "Koema Escuro").unwrap()));
    assert_eq!(choices[1].tema, Ok(theme::read(&dir, "Koema Claro").unwrap()));
    assert_eq!(
        choices[3].tema.as_ref().unwrap().css,
        ".taskbar { min-height: 40px; }\n"
    );
    let error = choices[2].tema.as_ref().unwrap_err();
    assert!(error.starts_with("linha 2: "), "{error}");
    assert!(error.contains("notacolor"), "{error}");
}

/// The bar's preview is the Tema chosen, and the old `color_scheme` of `appearance.toml` chooses
/// nothing: no Tema chosen is Koema Escuro whatever it says.
#[test]
fn the_preview_is_the_tema_chosen_and_the_old_scheme_key_chooses_nothing() {
    let dir = config_dir("themes-light");
    std::fs::write(dir.join("appearance.toml"), "color_scheme = \"light\"\n").unwrap();
    let dark = theme::read(&dir, "Koema Escuro").unwrap();
    let light = theme::read(&dir, "Koema Claro").unwrap();
    assert_eq!(themes::page(&dir).preview.unwrap().tema, Ok(dark));
    std::fs::write(dir.join("shell.toml"), "theme = \"Koema Claro\"\n").unwrap();
    assert_eq!(themes::page(&dir).preview.unwrap().tema, Ok(light));
}

/// What the page says in a line: the Tema changes the apps and the windows too, and "Claro ou
/// escuro" found by the search leads here, no longer to Aparência.
#[test]
fn the_page_says_the_tema_changes_the_apps_and_the_windows_too() {
    let dir = config_dir("themes-says");
    let page = themes::page(&dir);
    assert!(
        page.about.contains("janelas") && page.about.contains("aplicativos"),
        "{}",
        page.about
    );
    assert!(
        !page.about.contains('\n') && page.about.len() < 100,
        "{}",
        page.about
    );
    let pages = [page];
    assert_eq!(koema_painel::search(&pages, "claro ou escuro"), [(0, 0)]);
}

#[test]
fn a_chosen_tema_not_in_the_folder_is_listed_chosen_with_its_error() {
    let dir = config_dir("themes-gone");
    std::fs::write(dir.join("shell.toml"), "theme = \"gone.css\"\n").unwrap();
    let page = themes::page(&dir);
    assert!(page.settings[0].written);
    assert_eq!(page.settings[0].value.as_str(), Some("gone.css"));
    let last = choices(&page).last().unwrap();
    assert_eq!(last.value, "gone.css");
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
