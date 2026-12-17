//! "Vidro Líquido e animações": the quality of the effects
//! and the direction of the light, `[effects] quality` and `light` in `koema-comp.toml`, whether and
//! how slowly windows animate, `[animations] enabled` and `duration_factor`, and how they go to
//! their icons, `[animations] minimize`.

use std::path::PathBuf;

use koema_config::{
    koema_comp::{Animations, Effects, KoemaComp, Level, Light, Minimize, Quality},
    load,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_the_key_the_quality_is_automatic() {
    assert_eq!(
        KoemaComp::default().effects,
        Effects {
            quality: Quality::Auto,
            light: Light::TopLeft,
        }
    );
}

#[test]
fn the_file_sets_each_quality() {
    let dir = config_dir("effects-quality");
    for (name, quality) in [
        ("auto", Quality::Auto),
        ("high", Quality::Fixed(Level::High)),
        ("medium", Quality::Fixed(Level::Medium)),
        ("low", Quality::Fixed(Level::Low)),
    ] {
        std::fs::write(
            dir.join("koema-comp.toml"),
            format!("[effects]\nquality = \"{name}\"\n"),
        )
        .unwrap();
        let loaded = load(&dir, &KoemaComp::default());
        assert_eq!(loaded.errors, vec![], "{name}");
        assert_eq!(loaded.config.effects.quality, quality, "{name}");
        assert_eq!(quality.name(), name);
    }
}

#[test]
fn a_quality_it_does_not_know_is_an_error_of_its_line_which_keeps_the_one_in_force() {
    let dir = config_dir("effects-quality-invalid");
    let in_force = KoemaComp {
        effects: Effects {
            quality: Quality::Fixed(Level::Medium),
            ..Effects::default()
        },
        ..KoemaComp::default()
    };
    for text in ["quality = \"ultra\"", "quality = 2", "quality = \"High\""] {
        std::fs::write(
            dir.join("koema-comp.toml"),
            format!("[frame]\nshadow = true\n[effects]\n{text}\n"),
        )
        .unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{text}");
        let errors: Vec<_> = loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect();
        assert_eq!(
            errors,
            [(
                Some(4),
                "quality: precisa ser \"auto\", \"high\", \"medium\" ou \"low\""
            )],
            "{text}"
        );
    }
}

#[test]
fn the_file_sets_each_of_the_eight_directions_of_the_light() {
    let dir = config_dir("effects-light");
    for (name, light, towards) in [
        ("top", Light::Top, (0.0, -1.0)),
        ("top_right", Light::TopRight, (1.0, -1.0)),
        ("right", Light::Right, (1.0, 0.0)),
        ("bottom_right", Light::BottomRight, (1.0, 1.0)),
        ("bottom", Light::Bottom, (0.0, 1.0)),
        ("bottom_left", Light::BottomLeft, (-1.0, 1.0)),
        ("left", Light::Left, (-1.0, 0.0)),
        ("top_left", Light::TopLeft, (-1.0, -1.0)),
    ] {
        std::fs::write(
            dir.join("koema-comp.toml"),
            format!("[effects]\nlight = \"{name}\"\n"),
        )
        .unwrap();
        let loaded = load(&dir, &KoemaComp::default());
        assert_eq!(loaded.errors, vec![], "{name}");
        assert_eq!(loaded.config.effects.light, light, "{name}");
        assert_eq!(light.name(), name);
        let (x, y) = light.towards();
        let length = f32::hypot(towards.0, towards.1);
        assert!(
            (x - towards.0 / length).abs() < 1e-6 && (y - towards.1 / length).abs() < 1e-6,
            "{name}: ({x}, {y})"
        );
    }
}

#[test]
fn a_light_it_does_not_know_is_an_error_of_its_line_which_keeps_the_one_in_force() {
    let dir = config_dir("effects-light-invalid");
    let in_force = KoemaComp {
        effects: Effects {
            light: Light::Bottom,
            ..Effects::default()
        },
        ..KoemaComp::default()
    };
    for text in ["light = \"north\"", "light = 45", "light = \"Top\""] {
        std::fs::write(dir.join("koema-comp.toml"), format!("[effects]\n{text}\n")).unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{text}");
        let errors: Vec<_> = loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect();
        assert_eq!(
            errors,
            [(
                Some(2),
                "light: precisa ser \"top\", \"top_right\", \"right\", \"bottom_right\", \"bottom\", \
                 \"bottom_left\", \"left\" ou \"top_left\""
            )],
            "{text}"
        );
    }
}

#[test]
fn without_the_section_animations_are_on_at_their_normal_duration() {
    assert_eq!(
        KoemaComp::default().animations,
        Animations {
            enabled: true,
            duration_factor: 1.0,
            minimize: Minimize::Shrink,
        }
    );
}

#[test]
fn the_file_turns_animations_off_and_sets_their_duration_factor() {
    let dir = config_dir("animations");
    for (text, animations) in [
        ("enabled = false", (false, 1.0)),
        ("duration_factor = 0", (true, 0.0)),
        ("duration_factor = 0.5", (true, 0.5)),
        ("duration_factor = 4", (true, 4.0)),
        ("enabled = true\nduration_factor = 2.5", (true, 2.5)),
    ] {
        std::fs::write(dir.join("koema-comp.toml"), format!("[animations]\n{text}\n")).unwrap();
        let loaded = load(&dir, &KoemaComp::default());
        assert_eq!(loaded.errors, vec![], "{text}");
        let got = &loaded.config.animations;
        assert_eq!((got.enabled, got.duration_factor), animations, "{text}");
    }
}

#[test]
fn a_wrong_animations_key_is_an_error_of_its_line_which_keeps_the_value_in_force() {
    let dir = config_dir("animations-invalid");
    let in_force = KoemaComp {
        animations: Animations {
            enabled: false,
            duration_factor: 2.0,
            ..Animations::default()
        },
        ..KoemaComp::default()
    };
    // the other key, valid, keeps its own line
    for (text, reason) in [
        (
            "enabled = 1\nduration_factor = 2",
            "enabled: precisa ser true ou false",
        ),
        (
            "enabled = \"no\"\nduration_factor = 2",
            "enabled: precisa ser true ou false",
        ),
        (
            "duration_factor = -0.5\nenabled = false",
            "duration_factor: precisa ser um número de 0 a 4",
        ),
        (
            "duration_factor = 4.5\nenabled = false",
            "duration_factor: precisa ser um número de 0 a 4",
        ),
        (
            "duration_factor = \"fast\"\nenabled = false",
            "duration_factor: precisa ser um número de 0 a 4",
        ),
        (
            "duration_factor = nan\nenabled = false",
            "duration_factor: precisa ser um número de 0 a 4",
        ),
    ] {
        std::fs::write(dir.join("koema-comp.toml"), format!("[animations]\n{text}\n")).unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{text}");
        let errors: Vec<_> = loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect();
        assert_eq!(errors, [(Some(2), reason)], "{text}");
    }
}

#[test]
fn the_file_picks_how_a_window_goes_to_its_icon() {
    let dir = config_dir("minimize");
    for (text, minimize) in [
        ("minimize = \"shrink\"", Minimize::Shrink),
        ("minimize = \"genie\"", Minimize::Genie),
    ] {
        std::fs::write(dir.join("koema-comp.toml"), format!("[animations]\n{text}\n")).unwrap();
        let loaded = load(&dir, &KoemaComp::default());
        assert_eq!(loaded.errors, vec![], "{text}");
        assert_eq!(loaded.config.animations.minimize, minimize, "{text}");
    }
}

#[test]
fn a_minimize_it_does_not_know_is_an_error_of_its_line_which_keeps_the_one_in_force() {
    let dir = config_dir("minimize-invalid");
    let in_force = KoemaComp {
        animations: Animations {
            minimize: Minimize::Genie,
            ..Animations::default()
        },
        ..KoemaComp::default()
    };
    for text in ["minimize = \"lamp\"", "minimize = \"Genie\"", "minimize = 1"] {
        std::fs::write(
            dir.join("koema-comp.toml"),
            format!("[animations]\nenabled = true\n{text}\n"),
        )
        .unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{text}");
        let errors: Vec<_> = loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect();
        assert_eq!(
            errors,
            [(Some(3), "minimize: precisa ser \"shrink\" ou \"genie\"")],
            "{text}"
        );
    }
}
