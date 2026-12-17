//! `weather.toml`: the city and the units. No city is the file missing, empty or without
//! `[city]`; a file that does not read changes nothing and says why; a city is never half of one
//! and half of another.

use std::path::PathBuf;

use koema_config::{
    FileError, example, load,
    weather::{City, Units, Weather, save_city},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-weather-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn lisbon() -> City {
    City {
        name: "Lisboa".into(),
        region: Some("Distrito de Lisboa".into()),
        country: Some("Portugal".into()),
        latitude: 38.72509,
        longitude: -9.1498,
        timezone: Some("Europe/Lisbon".into()),
    }
}

fn tokyo() -> City {
    City {
        name: "Tokyo".into(),
        region: None,
        country: Some("Japan".into()),
        latitude: 35.6895,
        longitude: 139.69171,
        timezone: None,
    }
}

const LISBON: &str = "[city]\nname = \"Lisboa\"\nregion = \"Distrito de Lisboa\"\ncountry = \"Portugal\"\nlatitude = 38.72509\nlongitude = -9.1498\ntimezone = \"Europe/Lisbon\"\n";

#[test]
fn without_a_file_there_is_no_city_and_the_units_are_the_systems() {
    let dir = config_dir("absent");
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.warnings, vec![]);
    assert_eq!(loaded.config.city(), None);
    assert_eq!(loaded.config.units, Units::Auto);
    // an empty file and a file with only the units are the same
    std::fs::write(dir.join("weather.toml"), "").unwrap();
    assert_eq!(load(&dir, &Weather::default()).config.city(), None);
    std::fs::write(dir.join("weather.toml"), "units = \"imperial\"\n").unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(
        (loaded.config.city(), loaded.config.units),
        (None, Units::Imperial)
    );
}

#[test]
fn the_file_gives_the_city_whole() {
    let dir = config_dir("valid");
    std::fs::write(dir.join("weather.toml"), format!("units = \"metric\"\n{LISBON}")).unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.city(), Some(lisbon()));
    assert_eq!(loaded.config.units, Units::Metric);
}

#[test]
fn a_city_needs_only_its_name_and_coordinates_and_integers_are_degrees() {
    let dir = config_dir("minimal");
    std::fs::write(
        dir.join("weather.toml"),
        "[city]\nname = \"Greenwich\"\nlatitude = 51\nlongitude = 0\n",
    )
    .unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.errors, vec![]);
    let city = loaded.config.city().expect("a city");
    assert_eq!(
        (city.name.as_str(), city.latitude, city.longitude),
        ("Greenwich", 51.0, 0.0)
    );
    assert_eq!(city.label(), "Greenwich");
    assert_eq!((city.region, city.country, city.timezone), (None, None, None));
}

#[test]
fn saving_a_city_and_reading_it_back_gives_the_same_city() {
    let dir = config_dir("round-trip");
    let file = dir.join("weather.toml");
    save_city(&file, &lisbon()).unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.warnings, vec![]);
    assert_eq!(loaded.config.city(), Some(lisbon()));
    // the next city leaves nothing of the one before: no region, no zone
    save_city(&file, &tokyo()).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        !text.contains("Lisboa") && !text.contains("Europe/Lisbon") && !text.contains("Distrito"),
        "{text}"
    );
    assert_eq!(load(&dir, &Weather::default()).config.city(), Some(tokyo()));
}

#[test]
fn saving_keeps_the_comments_and_the_units_the_person_wrote() {
    let dir = config_dir("keeps");
    let file = dir.join("weather.toml");
    std::fs::write(
        &file,
        "# my weather\nunits = \"imperial\" # I like it\n\n# an unknown key\nextra = 1\n",
    )
    .unwrap();
    save_city(&file, &lisbon()).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    for kept in [
        "# my weather",
        "units = \"imperial\" # I like it",
        "# an unknown key",
        "extra = 1",
    ] {
        assert!(text.contains(kept), "{kept} lost in\n{text}");
    }
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.config.city(), Some(lisbon()));
    assert_eq!(loaded.config.units, Units::Imperial);
    // the unknown key is told, as for every file
    assert_eq!(loaded.warnings.len(), 1);
}

#[test]
fn a_city_with_nothing_to_stand_on_is_not_saved() {
    let dir = config_dir("invalid-save");
    let file = dir.join("weather.toml");
    for bad in [
        City {
            name: "  ".into(),
            ..lisbon()
        },
        City {
            latitude: f64::NAN,
            ..lisbon()
        },
        City {
            latitude: 91.0,
            ..lisbon()
        },
        City {
            longitude: f64::INFINITY,
            ..lisbon()
        },
        City {
            longitude: -180.5,
            ..lisbon()
        },
    ] {
        let error: FileError = save_city(&file, &bad).unwrap_err();
        assert_eq!(error.file, file);
        assert!(!file.exists(), "{bad:?} was written");
    }
}

#[test]
fn a_file_that_is_not_toml_changes_nothing_and_is_never_written_over() {
    let dir = config_dir("syntax");
    let file = dir.join("weather.toml");
    // at the start: no city, and the error to show
    std::fs::write(&file, "[city\nname = ").unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.config.city(), None);
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.errors[0].file, file);
    // later: the city that was in force stays
    let in_force = Weather::default().with_city(&lisbon());
    let loaded = load(&dir, &in_force);
    assert_eq!(loaded.config.city(), Some(lisbon()));
    assert_eq!(loaded.errors.len(), 1);
    // and the choice of a city does not replace the file the person can still mend
    assert!(save_city(&file, &tokyo()).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[city\nname = ");
}

#[test]
fn a_value_that_is_not_valid_keeps_the_city_in_force_whole() {
    let in_force = Weather::default().with_city(&lisbon());
    let dir = config_dir("bad-value");
    for (bad, key) in [
        ("latitude = 95.0", "latitude"),
        ("latitude = \"38\"", "latitude"),
        ("latitude = nan", "latitude"),
        ("longitude = 200", "longitude"),
        ("name = 5", "name"),
        ("name = \"\"", "name"),
        ("timezone = \"not a zone!\"", "timezone"),
        ("region = 1", "region"),
    ] {
        // the new city's text, with one key broken
        let tokyo = "[city]\nname = \"Tokyo\"\nlatitude = 35.6\nlongitude = 139.7\ncountry = \"Japan\"\n";
        let mut lines: Vec<&str> = tokyo.lines().filter(|line| !line.starts_with(key)).collect();
        lines.push(bad);
        std::fs::write(dir.join("weather.toml"), lines.join("\n")).unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config.city(), Some(lisbon()), "{bad}: a mix of the two");
        assert_eq!(loaded.errors.len(), 1, "{bad}: {:?}", loaded.errors);
        assert!(loaded.errors[0].reason.starts_with(key), "{:?}", loaded.errors);
        assert_eq!(loaded.rejected.len(), 1);
    }
}

#[test]
fn at_the_start_a_value_that_is_not_valid_leaves_no_city() {
    let dir = config_dir("bad-at-start");
    std::fs::write(
        dir.join("weather.toml"),
        "[city]\nname = \"Tokyo\"\nlatitude = 135.6\nlongitude = 139.7\n",
    )
    .unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.config.city(), None);
    assert_eq!(loaded.errors.len(), 1);
}

#[test]
fn a_city_missing_a_part_is_no_city_and_says_which() {
    let in_force = Weather::default();
    let dir = config_dir("missing");
    for (text, key) in [
        ("[city]\nlatitude = 1.5\nlongitude = 2.5\n", "name"),
        ("[city]\nname = \"X\"\nlongitude = 2.5\n", "latitude"),
        ("[city]\nname = \"X\"\nlatitude = 1.5\n", "longitude"),
    ] {
        std::fs::write(dir.join("weather.toml"), text).unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config.city(), None, "{text}");
        assert_eq!(loaded.errors.len(), 1, "{text}: {:?}", loaded.errors);
        assert!(loaded.errors[0].reason.starts_with(key), "{:?}", loaded.errors);
        assert_eq!(loaded.errors[0].line, Some(1));
    }
    // and with a city in force, it stays
    std::fs::write(dir.join("weather.toml"), "[city]\nname = \"X\"\n").unwrap();
    let kept = load(&dir, &Weather::default().with_city(&lisbon()));
    assert_eq!(kept.config.city(), Some(lisbon()));
    assert_eq!(kept.errors.len(), 1);
}

#[test]
fn removing_the_city_from_the_file_removes_it_from_the_widget() {
    let dir = config_dir("removed");
    std::fs::write(dir.join("weather.toml"), "units = \"metric\"\n").unwrap();
    let loaded = load(&dir, &Weather::default().with_city(&lisbon()));
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.city(), None);
}

#[test]
fn an_unknown_units_value_is_an_error_and_keeps_the_ones_in_force() {
    let dir = config_dir("bad-units");
    std::fs::write(dir.join("weather.toml"), "units = \"kelvin\"\n").unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!(loaded.config.units, Units::Auto);
    assert_eq!(loaded.errors.len(), 1);
    assert!(
        loaded.errors[0].reason.starts_with("units"),
        "{:?}",
        loaded.errors
    );
}

#[test]
fn a_name_too_long_or_a_wild_coordinate_is_refused() {
    let dir = config_dir("wild");
    for body in [
        format!(
            "name = \"{}\"\nlatitude = 1.0\nlongitude = 2.0\n",
            "x".repeat(201)
        ),
        "name = \"X\"\nlatitude = 1e400\nlongitude = 2.0\n".into(),
        "name = \"X\"\nlatitude = inf\nlongitude = 2.0\n".into(),
    ] {
        std::fs::write(dir.join("weather.toml"), format!("[city]\n{body}")).unwrap();
        let loaded = load(&dir, &Weather::default());
        assert_eq!(loaded.config.city(), None, "{body}");
        assert!(!loaded.errors.is_empty(), "{body}");
    }
}

#[test]
fn the_labels_of_a_list_say_where_without_saying_the_name_twice() {
    assert_eq!(lisbon().label(), "Lisboa, Distrito de Lisboa, Portugal");
    let sao_paulo = City {
        name: "São Paulo".into(),
        region: Some("São Paulo".into()),
        country: Some("Brasil".into()),
        ..lisbon()
    };
    assert_eq!(sao_paulo.label(), "São Paulo, Brasil");
    assert_eq!(tokyo().label(), "Tokyo, Japan");
}

#[test]
fn the_example_file_describes_every_key_and_reads_as_the_defaults() {
    let text = example::<Weather>();
    for key in [
        "units",
        "name",
        "region",
        "country",
        "latitude",
        "longitude",
        "timezone",
    ] {
        assert!(text.contains(key), "{key} is not in the example\n{text}");
    }
    let dir = config_dir("example");
    std::fs::write(dir.join("weather.toml"), &text).unwrap();
    let loaded = load(&dir, &Weather::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    assert_eq!(loaded.config, Weather::default());
}
