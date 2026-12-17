//! `[night_light]` in `koema-comp.toml`: the mode, the two times and the temperature.

use std::path::PathBuf;

use koema_config::{
    koema_comp::{KoemaComp, NightLight, NightLightMode},
    load,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_the_key_the_light_is_off_at_the_defaults() {
    assert_eq!(
        KoemaComp::default().night_light,
        NightLight {
            mode: NightLightMode::Off,
            from: 20 * 60,
            to: 6 * 60,
            temperature: 4000,
        }
    );
}

#[test]
fn the_file_sets_the_mode_the_times_and_the_temperature() {
    let dir = config_dir("night-light-valid");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[night_light]\nmode = \"schedule\"\nfrom = \"21:30\"\nto = \"05:05\"\ntemperature = 3200\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(
        loaded.config.night_light,
        NightLight {
            mode: NightLightMode::Schedule,
            from: 21 * 60 + 30,
            to: 5 * 60 + 5,
            temperature: 3200,
        }
    );
    for (text, mode) in [("off", NightLightMode::Off), ("on", NightLightMode::On)] {
        std::fs::write(
            dir.join("koema-comp.toml"),
            format!("[night_light]\nmode = \"{text}\"\n"),
        )
        .unwrap();
        assert_eq!(load(&dir, &KoemaComp::default()).config.night_light.mode, mode);
        assert_eq!(mode.name(), text);
    }
}

#[test]
fn an_invalid_value_keeps_the_one_in_force_and_is_an_error_of_its_key() {
    let dir = config_dir("night-light-invalid");
    let in_force = KoemaComp {
        night_light: NightLight {
            mode: NightLightMode::On,
            from: 22 * 60,
            to: 7 * 60,
            temperature: 3000,
        },
        ..KoemaComp::default()
    };
    for (key, text) in [
        ("mode", "\"sometimes\""),
        ("from", "\"25:00\""),
        ("from", "\"8:00\""),
        ("to", "\"06:60\""),
        ("to", "6"),
        ("temperature", "2000"),
        ("temperature", "7000"),
        ("temperature", "\"warm\""),
    ] {
        std::fs::write(
            dir.join("koema-comp.toml"),
            format!("[night_light]\n{key} = {text}\n"),
        )
        .unwrap();
        let loaded = load(&dir, &in_force);
        // the key that is wrong keeps its value; the keys the file leaves out are at the defaults
        let (kept, now, default) = (
            in_force.night_light,
            loaded.config.night_light,
            NightLight::default(),
        );
        let expected = match key {
            "mode" => NightLight {
                mode: kept.mode,
                ..default
            },
            "from" => NightLight {
                from: kept.from,
                ..default
            },
            "to" => NightLight {
                to: kept.to,
                ..default
            },
            _ => NightLight {
                temperature: kept.temperature,
                ..default
            },
        };
        assert_eq!(now, expected, "{key} = {text}");
        assert_eq!(loaded.errors.len(), 1, "{key} = {text}: {:?}", loaded.errors);
        assert_eq!(loaded.errors[0].line, Some(2));
    }
}
