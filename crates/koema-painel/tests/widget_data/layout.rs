//! How the pages are laid out in the sidebar and in themselves: the groups and their order, the
//! one line each page says of itself, and that no option is loose outside a section.

use koema_painel::{Page, pages_with};

use super::config_dir;

fn all() -> Vec<Page> {
    pages_with(&config_dir("layout"), None)
}

/// The groups in the order of the sidebar, each with the ids of its pages: the id is what
/// `--pagina` takes, so it never changes with the name or the group.
#[test]
fn the_pages_are_in_five_groups_of_plain_names_and_none_is_missing() {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    let pages = all();
    for page in &pages {
        match groups.last_mut() {
            Some((group, ids)) if *group == page.group => ids.push(page.id),
            // a group that comes back after another would be split in two in the sidebar
            _ => {
                assert!(
                    groups.iter().all(|(group, _)| *group != page.group),
                    "{} comes back in {:?}",
                    page.group,
                    page.id
                );
                groups.push((page.group.clone(), vec![page.id]));
            }
        }
    }
    let expected: [(&str, &[&str]); 5] = [
        (
            "Personalização",
            &[
                "taskbar",
                "themes",
                "island",
                "appearance",
                "effects",
                "animations",
            ],
        ),
        ("Janelas", &["windows", "tiling", "shortcuts"]),
        (
            "Dispositivos",
            &[
                "monitors",
                "luz-noturna",
                "keyboard",
                "mouse",
                "som",
                "impressoras",
            ],
        ),
        ("Rede", &["network", "bluetooth"]),
        (
            "Sistema",
            &[
                "energia",
                "usuarios",
                "datahora",
                "idioma",
                "acessibilidade",
                "atualizacoes",
                "aplicativos",
                "sobre",
            ],
        ),
    ];
    let got: Vec<(&str, &[&str])> = groups
        .iter()
        .map(|(group, ids)| (group.as_str(), ids.as_slice()))
        .collect();
    assert_eq!(got, expected);
    assert_eq!(pages.len(), 25);
    for (group, _) in &groups {
        for jargon in ["compositor", "Koema Shell", "Koema Comp"] {
            assert!(!group.contains(jargon), "{group:?} says {jargon:?}");
        }
    }
}

#[test]
fn every_page_says_in_one_short_line_what_it_is_for() {
    for page in all() {
        let about = page.about.trim();
        assert!(!about.is_empty(), "{}: no line", page.id);
        assert!(!about.contains('\n'), "{}: more than a line", page.id);
        assert!(
            about.chars().count() <= 120,
            "{}: {} characters, too long for one line",
            page.id,
            about.chars().count()
        );
        assert!(about.ends_with('.'), "{}: {about:?}", page.id);
    }
}

#[test]
fn no_option_is_loose_outside_a_section() {
    for page in all() {
        if let Some(first) = page.settings.first() {
            assert!(
                first.section.is_some(),
                "{}: {:?} is before the first section",
                page.id,
                first.name
            );
        }
        for setting in &page.settings {
            if let Some(title) = &setting.section {
                assert!(!title.trim().is_empty(), "{}: an empty title", page.id);
            }
        }
    }
}

/// The icon of a program on the Som page is the first the theme has, in the order of the names
/// (its own, then the generic ones), never the last resort only because a name that comes later
/// is in some other theme.
#[test]
fn an_icon_is_the_first_of_the_names_the_theme_has() {
    use koema_painel::first_known;
    let names = ["firefox", "audio-x-generic-symbolic", "audio-x-generic"];
    assert_eq!(first_known(&names, |_| true), "firefox");
    assert_eq!(
        first_known(&names, |name| name != "firefox"),
        "audio-x-generic-symbolic"
    );
    assert_eq!(
        first_known(&names, |name| name == "audio-x-generic"),
        "audio-x-generic"
    );
    // none known: the last, which the theme is likeliest to have
    assert_eq!(first_known(&names, |_| false), "audio-x-generic");
    assert_eq!(first_known(&[], |_| true), "");
}
