//! The Barra de Tarefas page: `pinned.toml` and `shell.toml` go in, its cards and the preview of
//! the bar on top come out.

use gtk4::gio;
use koema_config::shell::Clock;
use koema_painel::{App, Control, Lead, Page, Setting, taskbar};
use koema_shell::{pinned, theme};

use super::config_dir;

fn option<'a>(page: &'a Page, path: &[&str]) -> &'a Setting {
    page.settings.iter().find(|s| s.path == path).unwrap()
}

fn apps(page: &Page) -> Vec<&str> {
    match &option(page, &["apps"]).control {
        Control::Apps(apps) => apps.iter().map(|app| app.id.as_str()).collect(),
        other => panic!("{other:?}"),
    }
}

fn ids(setting: &Setting) -> Vec<&str> {
    setting
        .value
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect()
}

#[test]
fn without_the_files_the_page_shows_the_default_apps_and_the_24_hour_clock_with_the_date() {
    let dir = config_dir("taskbar-defaults");
    let page = taskbar::page(&dir);
    assert_eq!((page.id, page.name.as_str()), ("taskbar", "Barra de Tarefas"));
    assert_eq!(page.group, "Personalização");

    // what the bar pins without the file: the browser, the file manager and a terminal
    let default = pinned::default(&gio::AppInfo::all());
    let pinned = option(&page, &["apps"]);
    assert_eq!((pinned.file, pinned.written), ("pinned.toml", false));
    assert_eq!(ids(pinned), default);
    assert_eq!(apps(&page), default);
    assert_eq!(pinned.default.to_string(), pinned.value.to_string());

    let clock = option(&page, &["clock"]);
    assert_eq!(
        (clock.file, clock.value.as_str()),
        ("shell.toml", Some("24h-date"))
    );
    match &clock.control {
        Control::Choice(choices) => assert_eq!(
            choices.iter().map(|(v, l)| (*v, l.as_str())).collect::<Vec<_>>(),
            [
                ("24h-date", "24 horas, com a data"),
                ("24h", "24 horas"),
                ("12h-date", "12 horas, com a data"),
                ("12h", "12 horas"),
            ]
        ),
        other => panic!("{other:?}"),
    }

    let preview = page.preview.unwrap();
    assert_eq!(preview.clock, Clock::Hours24Date);
    assert_eq!(
        preview.apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        default
    );
    assert_eq!(preview.tema, Ok(theme::read(&dir, "Koema Escuro").unwrap()));
}

#[test]
fn the_pinned_file_gives_the_apps_in_its_order_and_one_not_installed_by_its_id() {
    let dir = config_dir("taskbar-pinned");
    std::fs::write(
        dir.join("pinned.toml"),
        "apps = [\"zeta-gone.desktop\", \"alfa-gone.desktop\"]\n",
    )
    .unwrap();
    let page = taskbar::page(&dir);
    assert!(option(&page, &["apps"]).written);
    let gone = |id: &str| App {
        id: id.into(),
        name: id.into(),
        icon: None,
    };
    let shown = [gone("zeta-gone.desktop"), gone("alfa-gone.desktop")];
    assert_eq!(option(&page, &["apps"]).control, Control::Apps(shown.to_vec()));
    assert_eq!(page.preview.unwrap().apps, shown);

    std::fs::write(dir.join("pinned.toml"), "apps = []\n").unwrap();
    assert_eq!(apps(&taskbar::page(&dir)), Vec::<&str>::new(), "none pinned");
}

#[test]
fn a_broken_pinned_file_dims_the_apps_with_its_line() {
    let dir = config_dir("taskbar-broken");
    std::fs::write(
        dir.join("pinned.toml"),
        "# meus\napps = [\"a.desktop\" \"b.desktop\"]\n",
    )
    .unwrap();
    let page = taskbar::page(&dir);
    let dimmed = option(&page, &["apps"]).dimmed.clone().unwrap();
    assert!(dimmed.why.contains(":2:"), "{}", dimmed.why);
    assert_eq!(dimmed.leads_to, Some(Lead::File(dir.join("pinned.toml"))));
    assert!(option(&page, &["clock"]).dimmed.is_none(), "another file");
}

#[test]
fn the_preview_shows_the_clock_and_the_tema_the_files_choose() {
    let dir = config_dir("taskbar-preview");
    std::fs::write(
        dir.join("shell.toml"),
        "clock = \"12h\"\ntheme = \"Koema Claro\"\n",
    )
    .unwrap();
    let preview = taskbar::page(&dir).preview.unwrap();
    assert_eq!(preview.clock, Clock::Hours12);
    assert_eq!(preview.tema, Ok(theme::read(&dir, "Koema Claro").unwrap()));

    // no Tema chosen: Koema Escuro, whatever the old key of appearance.toml says
    std::fs::write(dir.join("shell.toml"), "").unwrap();
    std::fs::write(dir.join("appearance.toml"), "color_scheme = \"light\"\n").unwrap();
    let preview = taskbar::page(&dir).preview.unwrap();
    assert_eq!(preview.tema, Ok(theme::read(&dir, "Koema Escuro").unwrap()));
}
