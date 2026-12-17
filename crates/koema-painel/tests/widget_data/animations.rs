//! The Animações page: the level and the speed of `appearance.toml`, the animation of minimising
//! of `koema-comp.toml`, and the two old keys of `[animations]`, which show only while the file has
//! them; the level Koema Comp draws at goes in too.

use koema_config::toml_edit::value;
use koema_config::{appearance::Appearance, koema_comp::Level};
use koema_painel::{Control, Lead, Page, animations, change, query::Running};

use super::config_dir;

const LEVEL: &[&str] = &["motion", "level"];
const ENABLED: &[&str] = &["animations", "enabled"];

#[test]
fn without_the_files_each_option_shows_its_default_and_its_control() {
    let page = animations::page(&config_dir("animations-defaults"), None);
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str()),
        ("animations", "Personalização", "Animações")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| {
            (
                s.file,
                s.path.join("."),
                s.name.as_str(),
                s.value.to_string(),
                &s.control,
            )
        })
        .collect();
    let level = Control::Segmented(vec![
        ("all", "Todas".into()),
        ("reduced", "Reduzidas".into()),
        ("none", "Nenhuma".into()),
    ]);
    let speed = Control::Slider {
        min: 0.25,
        max: 4.0,
        step: 0.25,
    };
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
                "appearance.toml",
                "motion.level".to_owned(),
                "Nível das animações",
                "\"all\"".to_owned(),
                &level
            ),
            (
                "appearance.toml",
                "motion.speed".to_owned(),
                "Velocidade das animações",
                "1.0".to_owned(),
                &speed
            ),
            (
                "koema-comp.toml",
                "animations.minimize".to_owned(),
                "Animação de minimizar",
                "\"shrink\"".to_owned(),
                &minimize
            ),
            (
                "koema-comp.toml",
                "animations.enabled".to_owned(),
                "Animações do Koema Comp ligadas",
                "true".to_owned(),
                &Control::Switch
            ),
            (
                "koema-comp.toml",
                "animations.duration_factor".to_owned(),
                "Duração das animações do Koema Comp",
                "1.0".to_owned(),
                &duration
            ),
        ]
    );
    for setting in &page.settings {
        assert!(!setting.written && setting.dimmed.is_none() && setting.error.is_none());
        assert!(!setting.description.contains('\n'), "{}", setting.name);
    }
}

/// The two keys of before the level are lines of the page only while the file has them: a page
/// that never had them has no line for them, and one that had them keeps its way back.
#[test]
fn the_old_keys_show_only_while_the_file_has_them_and_their_reset_takes_them_out() {
    let dir = config_dir("animations-old-keys");
    let shown = |page: &Page| page.settings.iter().map(|s| !s.hidden).collect::<Vec<_>>();
    assert_eq!(
        shown(&animations::page(&dir, None)),
        [true, true, true, false, false]
    );

    std::fs::write(
        dir.join("koema-comp.toml"),
        "# o meu\n[animations]\nenabled = false # desligadas\nduration_factor = 2.5\nminimize = \"genie\"\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    assert_eq!(shown(&page), [true, true, true, true, true]);
    let values: Vec<_> = page.settings.iter().map(|s| s.value.to_string()).collect();
    assert_eq!(values[3..], ["false", "2.5"]);
    for setting in &page.settings[3..] {
        assert!(setting.written && setting.resettable(), "{}", setting.name);
        assert!(
            setting.description.contains("Koema Comp") && setting.description.contains("nível"),
            "it says what it still rules: {}",
            setting.description
        );
    }

    // their reset goes back to the default and takes the key out; the rest of the file stays
    change(&dir, &page.settings[3], None).unwrap();
    change(&dir, &page.settings[4], None).unwrap();
    let text = std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap();
    assert!(
        text.contains("# o meu") && text.contains("minimize = \"genie\"") && !text.contains("enabled"),
        "{text}"
    );
    assert!(!text.contains("duration_factor"), "{text}");
    assert_eq!(
        shown(&animations::page(&dir, None)),
        [true, true, true, false, false]
    );
}

/// Each line of the page has an icon of its own, the two old keys' too: a line that shows an icon
/// another line has is taken for it.
#[test]
fn each_line_of_the_page_has_an_icon_of_its_own_with_the_old_keys_too() {
    let dir = config_dir("animations-icons");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nenabled = false\nduration_factor = 2.5\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    assert_eq!(page.settings.len(), 5);
    let mut icons: Vec<_> = page.settings.iter().map(|s| s.icon).collect();
    icons.sort_unstable();
    icons.dedup();
    assert_eq!(
        icons.len(),
        5,
        "the icons of the five lines: {:?}",
        page.settings.iter().map(|s| s.icon).collect::<Vec<_>>()
    );
}

#[test]
fn the_level_none_dims_what_only_matters_with_animations_and_leads_to_it() {
    let dir = config_dir("animations-level-none");
    std::fs::write(
        dir.join("appearance.toml"),
        "[motion]\nlevel = \"none\"\nspeed = 2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nenabled = true\nduration_factor = 2\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    let values: Vec<_> = page.settings.iter().map(|s| s.value.to_string()).collect();
    assert_eq!(
        values,
        ["\"none\"", "2.0", "\"shrink\"", "true", "2.0"],
        "what is stored is shown"
    );
    assert!(page.settings[0].dimmed.is_none(), "the level is the way back");
    for setting in &page.settings[1..] {
        let dimmed = setting.dimmed.as_ref().expect(&setting.name);
        assert_eq!(dimmed.why, "Vale só com as animações ligadas.");
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::Setting {
                page: "animations",
                path: LEVEL
            })
        );
    }
    // reduced dims nothing: it only takes the bounce
    std::fs::write(dir.join("appearance.toml"), "[motion]\nlevel = \"reduced\"\n").unwrap();
    let page = animations::page(&dir, None);
    assert!(page.settings.iter().all(|s| s.dimmed.is_none()));
}

#[test]
fn the_old_switch_off_dims_the_minimising_and_the_old_duration_and_leads_to_itself() {
    let dir = config_dir("animations-old-off");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nenabled = false\nminimize = \"genie\"\nduration_factor = 2.5\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    let values: Vec<_> = page.settings.iter().map(|s| s.value.to_string()).collect();
    assert_eq!(values, ["\"all\"", "1.0", "\"genie\"", "false", "2.5"]);
    // the level and the speed are the Shell's too: only Koema Comp's own are dimmed
    assert!(page.settings[0].dimmed.is_none() && page.settings[1].dimmed.is_none());
    assert!(
        page.settings[3].dimmed.is_none(),
        "the switch itself is the way back"
    );
    for setting in [&page.settings[2], &page.settings[4]] {
        let dimmed = setting.dimmed.as_ref().expect(&setting.name);
        assert_eq!(dimmed.why, "Vale só com as animações ligadas.");
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::Setting {
                page: "animations",
                path: ENABLED
            })
        );
        assert!(
            setting.resettable() || !setting.written,
            "still goes back to its default"
        );
    }
}

#[test]
fn a_value_written_by_hand_that_is_not_valid_shows_the_default_with_why() {
    let dir = config_dir("animations-invalid");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nminimize = \"gira\"\nduration_factor = 9\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[motion]\nlevel = \"muito\"\nspeed = 9\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    let [level, speed, minimize, enabled, duration] = &page.settings[..] else {
        panic!("{:?}", page.settings)
    };
    assert_eq!(level.value.as_str(), Some("all"));
    assert!(level.error.as_ref().unwrap().contains("\"reduced\""));
    assert_eq!(speed.value.as_float(), Some(1.0));
    assert!(speed.error.as_ref().unwrap().contains("0.25 a 4"));
    assert_eq!(minimize.value.as_str(), Some("shrink"));
    assert!(minimize.error.as_ref().unwrap().contains("\"genie\""));
    assert_eq!(duration.value.as_float(), Some(1.0));
    assert!(duration.error.as_ref().unwrap().contains("de 0 a 4"));
    assert!(
        enabled.error.is_none() && enabled.hidden,
        "its key is not in the file"
    );
    assert!(level.written && minimize.written && level.dimmed.is_none());
}

/// "Menos movimento" is the stricter of the two: every line is dimmed, whatever the level says,
/// with the way to the switch, and what is stored is shown as it is.
#[test]
fn with_less_movement_every_line_is_dimmed_and_leads_to_the_switch_whatever_the_level() {
    let dir = config_dir("animations-less-movement");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nenabled = false\nduration_factor = 2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nreduce_motion = true\n[motion]\nlevel = \"all\"\nspeed = 3\n",
    )
    .unwrap();
    let page = animations::page(&dir, None);
    assert_eq!(page.settings.len(), 5);
    for setting in &page.settings {
        let dimmed = setting.dimmed.as_ref().expect(&setting.name);
        assert_eq!(dimmed.why, "Desligadas por Acessibilidade (Menos movimento).");
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::Setting {
                page: "acessibilidade",
                path: &["accessibility", "reduce_motion"]
            })
        );
    }
    let values: Vec<_> = page.settings.iter().map(|s| s.value.to_string()).collect();
    assert_eq!(values, ["\"all\"", "3.0", "\"shrink\"", "false", "2.0"]);
}

#[test]
fn the_level_and_the_speed_are_written_in_place_and_the_configuration_reads_them() {
    let dir = config_dir("animations-write");
    let file = dir.join("appearance.toml");
    std::fs::write(&file, "# o meu\n[wallpaper]\nmode = \"fit\" # ajustar\n").unwrap();
    let page = animations::page(&dir, None);
    change(&dir, &page.settings[0], Some(value("reduced"))).unwrap();
    change(&dir, &page.settings[1], Some(value(2.0))).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# o meu") && text.contains("mode = \"fit\" # ajustar"),
        "{text}"
    );
    let motion = koema_config::load(&dir, &Appearance::default()).config.motion;
    assert_eq!((motion.level.name(), motion.speed), ("reduced", 2.0));
    // back to the default takes the key out, and the file keeps only what differs
    let page = animations::page(&dir, None);
    change(&dir, &page.settings[0], Some(value("all"))).unwrap();
    change(&dir, &page.settings[1], None).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("level") && !text.contains("speed"), "{text}");
}

/// The Gênio at the low level is the shrink: the card says so while Koema Comp draws at
/// it, and only then.
#[test]
fn the_genie_at_the_low_level_says_it_shrinks() {
    let dir = config_dir("animations-genie-low");
    let note = "o Gênio aparece como encolhimento";
    let at = |level| Running {
        in_force: Some(level),
        ..Running::default()
    };
    let says = |running: Option<&Running>| animations::page(&dir, running).settings[2].description.clone();
    assert!(!says(Some(&at(Level::Low))).contains(note), "the shrink chosen");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nminimize = \"genie\"\n",
    )
    .unwrap();
    assert!(says(Some(&at(Level::Low))).contains(note));
    assert!(!says(Some(&at(Level::Medium))).contains(note));
    assert!(!says(None).contains(note));
}
