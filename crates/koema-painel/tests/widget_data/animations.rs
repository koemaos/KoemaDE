//! The Animações page: `koemawm.toml` and the level koemaWM draws at go in, its cards come out.

use koema_config::koemawm::Level;
use koema_painel::{Control, Lead, animations, query::Running};

use super::config_dir;

#[test]
fn without_the_file_each_option_shows_its_default_and_its_control() {
    let page = animations::page(&config_dir("animations-defaults"), None);
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str()),
        ("animations", "Aparência do compositor", "Animações")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.path.join("."), s.name.as_str(), s.value.to_string(), &s.control))
        .collect();
    let minimize = Control::Segmented(vec![("shrink", "Encolher".into()), ("genie", "Gênio".into())]);
    let duration = Control::Slider {
        min: 0.0,
        max: 4.0,
        step: 0.25,
    };
    assert_eq!(
        shown,
        [
            (
                "animations.enabled".to_owned(),
                "Animações ligadas",
                "true".to_owned(),
                &Control::Switch
            ),
            (
                "animations.minimize".to_owned(),
                "Animação de minimizar",
                "\"shrink\"".to_owned(),
                &minimize
            ),
            (
                "animations.duration_factor".to_owned(),
                "Duração das animações",
                "1.0".to_owned(),
                &duration
            ),
        ]
    );
    for setting in &page.settings {
        assert_eq!(setting.file, "koemawm.toml");
        assert!(!setting.written && setting.dimmed.is_none() && setting.error.is_none());
        assert!(!setting.description.contains('\n'), "{}", setting.name);
    }
}

#[test]
fn turned_off_the_minimise_and_the_duration_are_dimmed_and_lead_to_the_switch() {
    let dir = config_dir("animations-off");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[animations]\nenabled = false\nminimize = \"genie\"\nduration_factor = 2.5\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    let values: Vec<_> = page.settings.iter().map(|s| s.value.to_string()).collect();
    assert_eq!(values, ["false", "\"genie\"", "2.5"]);
    assert!(page.settings.iter().all(|s| s.written));
    assert!(page.settings[0].dimmed.is_none());
    for setting in &page.settings[1..] {
        let dimmed = setting.dimmed.as_ref().expect("dimmed");
        assert_eq!(dimmed.why, "Vale só com as animações ligadas.");
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::Setting {
                page: "animations",
                path: &["animations", "enabled"]
            })
        );
        assert!(setting.resettable(), "still goes back to its default");
    }
}

#[test]
fn a_value_written_by_hand_that_is_not_valid_shows_the_default_with_why() {
    let dir = config_dir("animations-invalid");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[animations]\nminimize = \"gira\"\nduration_factor = 9\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    let [enabled, minimize, duration] = &page.settings[..] else {
        panic!("{:?}", page.settings)
    };
    assert!(enabled.error.is_none());
    assert_eq!(minimize.value.as_str(), Some("shrink"));
    assert!(minimize.error.as_ref().unwrap().contains("\"genie\""));
    assert_eq!(duration.value.as_float(), Some(1.0));
    assert!(duration.error.as_ref().unwrap().contains("de 0 a 4"));
    assert!(minimize.written && minimize.dimmed.is_none());
}

/// The Gênio at the low level is the shrink: the card says so while koemaWM draws at
/// it, and only then.
#[test]
fn the_genie_at_the_low_level_says_it_shrinks() {
    let dir = config_dir("animations-genie-low");
    let note = "o Gênio aparece como encolhimento";
    let at = |level| Running {
        in_force: Some(level),
        ..Running::default()
    };
    let says = |running: Option<&Running>| animations::page(&dir, running).settings[1].description.clone();
    assert!(!says(Some(&at(Level::Low))).contains(note), "the shrink chosen");
    std::fs::write(dir.join("koemawm.toml"), "[animations]\nminimize = \"genie\"\n").unwrap();
    assert!(says(Some(&at(Level::Low))).contains(note));
    assert!(!says(Some(&at(Level::Medium))).contains(note));
    assert!(!says(None).contains(note));
}
