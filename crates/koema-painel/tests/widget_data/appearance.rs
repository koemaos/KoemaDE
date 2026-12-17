//! The Aparência page: `appearance.toml` goes in, its cards come out.

use koema_config::toml_edit::value;
use koema_painel::{Control, Lead, Page, Setting, appearance, change};

use super::config_dir;

fn option<'a>(page: &'a Page, path: &[&str]) -> &'a Setting {
    page.settings.iter().find(|s| s.path == path).unwrap()
}

/// Each card's name and value, in the page's order; `-` for a key whose default is to be left out.
fn shown(page: &Page) -> Vec<(&str, &str)> {
    page.settings
        .iter()
        .map(|s| (s.name.as_str(), s.value.as_str().unwrap_or("-")))
        .collect()
}

#[test]
fn without_the_file_every_option_shows_its_default_with_nothing_to_reset() {
    let page = appearance::page(&config_dir("appearance-defaults"));
    assert_eq!(page.id, "appearance");
    assert_eq!(page.name, "Aparência");
    assert_eq!(page.group, "Personalização");
    assert_eq!(
        shown(&page),
        [
            ("Imagem do papel de parede", "-"),
            ("Como a imagem ocupa a tela", "fill"),
            ("Cor do fundo", "#24364d"),
        ]
    );
    for setting in &page.settings {
        assert_eq!(setting.file, "appearance.toml");
        assert!(!setting.written, "{}", setting.name);
        assert_eq!(
            setting.value.to_string(),
            setting.default.to_string(),
            "{}",
            setting.name
        );
        assert!(!setting.icon.is_empty(), "{}", setting.name);
        assert!(!setting.description.is_empty(), "{}", setting.name);
        assert!(!setting.description.contains('\n'), "one line: {}", setting.name);
    }
}

#[test]
fn each_option_has_its_control() {
    let page = appearance::page(&config_dir("appearance-controls"));
    let choices = |path: &[&str]| match &option(&page, path).control {
        Control::Segmented(choices) | Control::Choice(choices) => choices
            .iter()
            .map(|(value, label)| (*value, label.as_str()))
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        option(&page, &["wallpaper", "mode"]).control,
        Control::Choice(_)
    ));
    assert_eq!(
        choices(&["wallpaper", "mode"]),
        [
            ("fill", "Preencher"),
            ("fit", "Ajustar"),
            ("center", "Centralizar")
        ]
    );
    assert!(matches!(
        option(&page, &["wallpaper", "image"]).control,
        Control::Image
    ));
    assert!(matches!(
        option(&page, &["wallpaper", "color"]).control,
        Control::Color
    ));
}

#[test]
fn the_file_values_show_and_each_key_it_writes_can_be_reset_even_at_its_default() {
    let dir = config_dir("appearance-file");
    std::fs::write(
        dir.join("appearance.toml"),
        "[wallpaper]\nimage = \"/fotos/praia.jpg\"\nmode = \"fill\"\n",
    )
    .unwrap();
    let page = appearance::page(&dir);
    assert_eq!(
        shown(&page),
        [
            ("Imagem do papel de parede", "/fotos/praia.jpg"),
            ("Como a imagem ocupa a tela", "fill"),
            ("Cor do fundo", "#24364d"),
        ]
    );
    let written: Vec<_> = page
        .settings
        .iter()
        .filter(|s| s.written)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        written,
        ["Imagem do papel de parede", "Como a imagem ocupa a tela"]
    );
    assert!(page.settings.iter().all(|s| s.dimmed.is_none()));
}

/// Decided by the user on 2026-11-26: the Plumagem by default, the colour alone by a button,
/// and reset back to the Plumagem.
#[test]
fn the_image_card_shows_the_plumagem_by_default_offers_the_colour_alone_and_resets_to_the_plumagem() {
    let dir = config_dir("appearance-plumagem");
    let image = |dir| option(&appearance::page(dir), &["wallpaper", "image"]).clone();
    let label = |dir| appearance::image_label(&image(dir).value);
    assert_eq!(label(&dir), "Plumagem do Koema");
    assert!(
        option(&appearance::page(&dir), &["wallpaper", "mode"])
            .dimmed
            .is_none(),
        "the mode applies to the Plumagem too"
    );

    change(&dir, &image(&dir), Some(value(""))).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("appearance.toml")).unwrap(),
        "[wallpaper]\nimage = \"\"\n"
    );
    assert_eq!(label(&dir), "Só a cor");
    assert!(image(&dir).resettable());

    change(&dir, &image(&dir), None).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("appearance.toml")).unwrap(),
        "[wallpaper]\n"
    );
    assert_eq!(label(&dir), "Plumagem do Koema", "reset: the Plumagem again");

    change(&dir, &image(&dir), Some(value("/fotos/praia.jpg"))).unwrap();
    assert_eq!(label(&dir), "praia.jpg");
}

#[test]
fn with_the_colour_alone_the_mode_is_dimmed_and_leads_to_the_image() {
    let dir = config_dir("appearance-no-image");
    std::fs::write(dir.join("appearance.toml"), "[wallpaper]\nimage = \"\"\n").unwrap();
    let page = appearance::page(&dir);
    let dimmed: Vec<_> = page
        .settings
        .iter()
        .filter(|s| s.dimmed.is_some())
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(dimmed, ["Como a imagem ocupa a tela"]);
    let dimmed = option(&page, &["wallpaper", "mode"]).dimmed.as_ref().unwrap();
    assert_eq!(dimmed.why, "Vale só com uma imagem.");
    assert_eq!(
        dimmed.leads_to,
        Some(Lead::Setting {
            page: "appearance",
            path: &["wallpaper", "image"]
        })
    );
}

#[test]
fn a_file_that_is_not_toml_dims_every_option_with_the_reason_and_leads_to_the_file() {
    let dir = config_dir("appearance-broken");
    let file = dir.join("appearance.toml");
    std::fs::write(&file, "# claro\ncolor_scheme = \"light\"\n[wallpaper\n").unwrap();
    let page = appearance::page(&dir);
    for setting in &page.settings {
        let dimmed = setting.dimmed.as_ref().expect(&setting.name);
        assert!(
            dimmed
                .why
                .contains("appearance.toml:3: o arquivo não é TOML válido:"),
            "{}: {}",
            setting.name,
            dimmed.why
        );
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::File(file.clone())),
            "{}",
            setting.name
        );
    }
}

/// Claro ou escuro left this page for the Temas: no card for it, and a file of before, with the
/// old key and any value, shows the same page, undimmed, and keeps the line when another option
/// is written.
#[test]
fn the_old_color_scheme_key_has_no_card_and_a_file_with_it_is_no_error() {
    let dir = config_dir("appearance-old-key");
    let page = appearance::page(&dir);
    assert!(page.settings.iter().all(|s| s.path[0] != "color_scheme"));
    assert!(!page.about.is_empty() && page.about.len() < 100, "{}", page.about);
    assert_eq!(
        page.settings[0].section.as_deref(),
        Some("Papel de parede"),
        "the first card starts the only group"
    );
    assert!(
        page.settings
            .iter()
            .all(|s| s.section.is_none() || s.path == ["wallpaper", "image"])
    );
    assert!(koema_painel::search(&[page], "claro ou escuro").is_empty());

    for old in ["\"light\"", "\"escuro\"", "3"] {
        let file = dir.join("appearance.toml");
        std::fs::write(&file, format!("# mine\ncolor_scheme = {old}\n")).unwrap();
        let page = appearance::page(&dir);
        for setting in &page.settings {
            assert!(setting.dimmed.is_none(), "{old}: {}", setting.name);
            assert!(setting.error.is_none(), "{old}: {}", setting.name);
            assert!(!setting.written, "{old}: {}", setting.name);
        }
        change(&dir, option(&page, &["wallpaper", "mode"]), Some(value("fit"))).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.starts_with(&format!("# mine\ncolor_scheme = {old}\n")) && text.contains("mode = \"fit\""),
            "{text}"
        );
    }
}
