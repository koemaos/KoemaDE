//! The Janelas e Áreas de Trabalho page: `koema-comp.toml` goes in, its cards come out.

use koema_painel::{Control, windows};

use super::config_dir;

#[test]
fn without_the_file_each_option_shows_its_default_and_its_control() {
    let page = windows::page(&config_dir("windows-defaults"));
    assert_eq!(page.id, "windows");
    assert_eq!(page.group, "Janelas");
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.name.as_str(), s.value.to_string(), &s.control))
        .collect();
    let slider = |min, max, step| Control::Slider { min, max, step };
    assert_eq!(
        shown,
        [
            ("Cantos das janelas", "8".into(), &slider(0.0, 16.0, 1.0)),
            ("Sombra das janelas", "true".into(), &Control::Switch),
            (
                "Áreas de Trabalho ao começar",
                "1".into(),
                &slider(1.0, 10.0, 1.0)
            ),
        ]
    );
    for setting in &page.settings {
        assert_eq!(setting.file, "koema-comp.toml");
        assert!(!setting.written && setting.dimmed.is_none(), "{}", setting.name);
        assert!(!setting.description.contains('\n'), "{}", setting.name);
    }
}

#[test]
fn the_file_values_show() {
    let dir = config_dir("windows-file");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[frame]\ncorner_radius = 0\nshadow = false\n[workspaces]\ninitial = 4\n",
    )
    .unwrap();
    let page = windows::page(&dir);
    let values: Vec<_> = page.settings.iter().map(|s| s.value.to_string()).collect();
    assert_eq!(values, ["0", "false", "4"]);
    assert!(page.settings.iter().all(|s| s.written));
}
