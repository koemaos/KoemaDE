//! `[motion]` in `appearance.toml`: the level of the animations and their speed, and how they
//! compose with "Menos movimento"; and the growth of a Painel of the Ilha, which the compositor and
//! the preview of the Painel de Configurações both draw from.

use std::path::PathBuf;

use koema_config::{
    appearance::{AnimationLevel, Appearance, Motion},
    load,
    movement::{Curve, HEIGHT_FROM, WIDTH_SPAN, island_growth},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_the_section_every_animation_plays_at_the_normal_speed() {
    assert_eq!(
        Appearance::default().motion,
        Motion {
            level: AnimationLevel::All,
            speed: 1.0
        }
    );
    let dir = config_dir("motion-none-written");
    let loaded = load(&dir, &Appearance::default());
    assert_eq!(loaded.config.motion, Motion::default());
}

#[test]
fn the_file_sets_the_level_and_the_speed_and_a_whole_number_is_a_speed() {
    let dir = config_dir("motion-valid");
    for (text, level, speed) in [
        ("level = \"reduced\"\nspeed = 0.5\n", AnimationLevel::Reduced, 0.5),
        ("level = \"none\"\n", AnimationLevel::Off, 1.0),
        ("level = \"all\"\nspeed = 2\n", AnimationLevel::All, 2.0),
        ("speed = 4.0\n", AnimationLevel::All, 4.0),
        ("speed = 0.25\n", AnimationLevel::All, 0.25),
    ] {
        std::fs::write(dir.join("appearance.toml"), format!("[motion]\n{text}")).unwrap();
        let loaded = load(&dir, &Appearance::default());
        assert_eq!((&loaded.errors, &loaded.warnings), (&vec![], &vec![]), "{text}");
        assert_eq!(loaded.config.motion, Motion { level, speed }, "{text}");
    }
}

#[test]
fn an_invalid_value_keeps_the_one_in_force_and_is_an_error_of_its_key() {
    let dir = config_dir("motion-invalid");
    let in_force = Appearance {
        motion: Motion {
            level: AnimationLevel::Reduced,
            speed: 2.0,
        },
        ..Appearance::default()
    };
    for (text, key) in [
        ("level = \"some\"\n", "level"),
        ("level = true\n", "level"),
        ("speed = 0.1\n", "speed"),
        ("speed = 5\n", "speed"),
        ("speed = \"fast\"\n", "speed"),
        ("speed = 0\n", "speed"),
    ] {
        std::fs::write(dir.join("appearance.toml"), format!("[motion]\n{text}")).unwrap();
        let loaded = load(&dir, &in_force);
        // the key with the error keeps what was in force; a key the file leaves out is its default
        match key {
            "level" => assert_eq!(loaded.config.motion.level, AnimationLevel::Reduced, "{text}"),
            _ => assert_eq!(loaded.config.motion.speed, 2.0, "{text}"),
        }
        assert_eq!(loaded.errors.len(), 1, "{text}: {:?}", loaded.errors);
        assert!(
            loaded.errors[0].reason.contains(key) || loaded.errors[0].reason.contains("precisa"),
            "{text}: {:?}",
            loaded.errors
        );
    }
}

#[test]
fn menos_movimento_and_the_level_compose_by_the_more_restrictive() {
    let motion = |level, speed| Motion { level, speed };
    use AnimationLevel::{All, Off, Reduced};
    for (level, reduce_motion, animates, bounces) in [
        (All, false, true, true),
        (Reduced, false, true, false),
        (Off, false, false, false),
        // "Menos movimento" is the stricter whatever the level says
        (All, true, false, false),
        (Reduced, true, false, false),
        (Off, true, false, false),
    ] {
        let in_force = motion(level, 1.0).in_force(reduce_motion);
        assert_eq!(
            (in_force.animates(), in_force.bounces()),
            (animates, bounces),
            "{level:?}, Menos movimento {reduce_motion}"
        );
    }
    // what is stored is not touched: only the copy in force is
    let stored = motion(All, 2.0);
    assert_eq!(stored.in_force(true).speed, 2.0, "the speed stays what it was");
    assert_eq!(stored, motion(All, 2.0));
}

#[test]
fn the_speed_divides_the_duration_and_nothing_animating_has_none() {
    let motion = |level, speed| Motion { level, speed };
    for (speed, factor) in [(1.0, 1.0), (2.0, 0.5), (0.5, 2.0), (4.0, 0.25), (0.25, 4.0)] {
        assert_eq!(motion(AnimationLevel::All, speed).duration_factor(), factor);
        assert_eq!(motion(AnimationLevel::Reduced, speed).duration_factor(), factor);
        assert_eq!(motion(AnimationLevel::Off, speed).duration_factor(), 0.0);
    }
}

/// How far a Painel of the Ilha has grown at each tenth of a part of the time, to compare.
fn growth(opening: bool, bounce: bool) -> Vec<(f64, f64)> {
    (0..=1000)
        .map(|step| {
            let growth = island_growth(f64::from(step) / 1000.0, opening, bounce);
            (growth.width, growth.height)
        })
        .collect()
}

#[test]
fn the_painel_of_the_ilha_grows_in_width_first_and_only_the_bounce_passes_its_size() {
    let with = growth(true, true);
    let without = growth(true, false);
    for run in [&with, &without] {
        assert_eq!(run[0], (0.0, 0.0), "from the Widget");
        assert_eq!(run[1000], (1.0, 1.0), "to its own size");
    }
    // the width is further along than the height until the height has caught up
    assert!(
        with[300].0 > with[300].1 && without[300].0 > without[300].1,
        "{:?} {:?}",
        with[300],
        without[300]
    );
    // the height does not start before HEIGHT_FROM, the width ends by WIDTH_SPAN
    assert_eq!(with[(HEIGHT_FROM * 1000.0) as usize].1, 0.0);
    assert_eq!(with[(WIDTH_SPAN * 1000.0) as usize].0, 1.0);
    let past = |run: &[(f64, f64)]| run.iter().fold(0.0_f64, |most, (w, h)| most.max(*w).max(*h));
    assert!(
        (1.04..1.05).contains(&past(&with)),
        "about 4.5% over its size: {}",
        past(&with)
    );
    assert!(past(&without) <= 1.0, "no bounce: {}", past(&without));
    // closing never bounces, bounce or not, and only leaves
    for bounce in [true, false] {
        let leaving = growth(false, bounce);
        assert!(past(&leaving) <= 1.0, "{bounce}");
        assert_eq!(leaving[0], (0.0, 0.0));
        assert_eq!(leaving[1000], (1.0, 1.0));
    }
    // the curves are the ones the compositor's own tests know
    assert_eq!(Curve::MOVEMENT.at(0.0), 0.0);
}
