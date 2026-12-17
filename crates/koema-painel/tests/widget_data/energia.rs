//! The Energia page: `koema-comp.toml`'s `[idle]` goes in, the two cards of the times come out;
//! Bateria and Plano de energia are the services' (`koema_shell::power`, tested in the shell).

use koema_painel::{Control, energia, search};

use super::config_dir;

fn seconds(setting: &koema_painel::Setting) -> Vec<(i64, String)> {
    match &setting.control {
        Control::Seconds(choices) => choices.clone(),
        other => panic!("not a list of times: {other:?}"),
    }
}

#[test]
fn without_the_file_each_time_shows_its_default_among_the_usual_ones() {
    let page = energia::page(&config_dir("energia-defaults"));
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str(), page.icon),
        ("energia", "Sistema", "Energia", "battery-full-symbolic")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.path.join("."), s.name.as_str(), s.value.to_string()))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "idle.lock_after".to_owned(),
                "Bloquear e apagar a tela depois de",
                "300".to_owned()
            ),
            (
                "idle.suspend_on_battery_after".to_owned(),
                "Suspender na bateria depois de",
                "900".to_owned()
            ),
        ]
    );
    let labels = |setting| {
        seconds(setting)
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(&page.settings[0]),
        [
            "Nunca", "1 min", "2 min", "5 min", "10 min", "15 min", "30 min", "1 h"
        ]
    );
    assert_eq!(
        labels(&page.settings[1]),
        ["Nunca", "5 min", "10 min", "15 min", "30 min", "1 h"]
    );
    assert_eq!(seconds(&page.settings[0])[0].0, 0, "Nunca is 0");
    assert_eq!(page.settings[0].section.as_deref(), Some("Quando ninguém mexe"));
    for setting in &page.settings {
        assert_eq!(setting.file, "koema-comp.toml");
        assert!(!setting.written && setting.dimmed.is_none() && setting.error.is_none());
        assert!(!setting.description.contains('\n'), "{}", setting.name);
    }
}

#[test]
fn a_value_that_is_not_in_the_list_is_in_it_all_the_same() {
    let dir = config_dir("energia-odd");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[idle]\nlock_after = 450\nsuspend_on_battery_after = 5430\n",
    )
    .unwrap();
    let page = energia::page(&dir);
    let lock = seconds(&page.settings[0]);
    assert!(lock.contains(&(450, "7 min 30 s".to_owned())), "{lock:?}");
    assert!(
        lock.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "in order: {lock:?}"
    );
    let suspend = seconds(&page.settings[1]);
    assert!(
        suspend.contains(&(5430, "1 h 30 min 30 s".to_owned())),
        "{suspend:?}"
    );
    assert_eq!(page.settings[0].value.to_string(), "450");
}

#[test]
fn never_is_zero_and_the_time_is_said_exactly() {
    assert_eq!(energia::time_text(0), "Nunca");
    assert_eq!(energia::time_text(45), "45 s");
    assert_eq!(energia::time_text(7200), "2 h");
}

#[test]
fn the_search_finds_the_times() {
    let pages = [energia::page(&config_dir("energia-search"))];
    assert_eq!(search(&pages, "suspender bateria"), [(0, 1)]);
    assert_eq!(search(&pages, "bloquear apagar"), [(0, 0)]);
}
