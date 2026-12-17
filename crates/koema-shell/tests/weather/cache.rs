//! The cache form of the last answer: back and forth, and every way a file can be wrong.

use std::{ffi::OsString, path::PathBuf, time::Duration};

use koema_shell::weather::{
    cache::{self, MAX_SIZE, VERSION, decode, encode},
    forecast::Forecast,
    place::Place,
};
use serde_json::{Value, json};

use crate::fixture;

const NOW: i64 = 1_797_000_000;

fn place() -> Place {
    Place::new(-23.55, -46.63).unwrap()
}

fn forecast() -> Forecast {
    Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap()
}

fn stored() -> Value {
    serde_json::from_str(&encode(place(), &forecast(), NOW)).unwrap()
}

fn decoded(value: &Value, now: i64) -> Option<cache::Cached> {
    decode(&serde_json::to_vec(value).unwrap(), now)
}

#[test]
fn what_is_kept_comes_back_with_its_age() {
    let text = encode(place(), &forecast(), NOW);
    assert!(text.len() < 4096, "{} bytes", text.len());
    let cached = decode(text.as_bytes(), NOW + 600).expect("a cache");
    assert_eq!(cached.place, place());
    assert_eq!(cached.forecast, forecast());
    assert_eq!(cached.age, Duration::from_secs(600));
    // the moment it was got is the moment it is read: new
    assert_eq!(decode(text.as_bytes(), NOW).unwrap().age, Duration::ZERO);
    // a day later
    assert_eq!(
        decode(text.as_bytes(), NOW + 86_400).unwrap().age,
        Duration::from_secs(86_400)
    );
}

#[test]
fn a_clock_set_back_leaves_no_way_to_tell_the_age_so_the_file_is_not_used() {
    let text = encode(place(), &forecast(), NOW);
    assert_eq!(decode(text.as_bytes(), NOW - 1), None);
    assert_eq!(decode(text.as_bytes(), 0), None);
    assert_eq!(decode(text.as_bytes(), i64::MIN), None);
}

#[test]
fn a_file_that_is_not_a_cache_is_no_cache() {
    for (what, bytes) in [
        ("empty", Vec::new()),
        ("text", b"hello".to_vec()),
        (
            "cut",
            encode(place(), &forecast(), NOW).as_bytes()[..200].to_vec(),
        ),
        ("an empty object", b"{}".to_vec()),
        ("an array", b"[]".to_vec()),
        ("null", b"null".to_vec()),
        ("not utf-8", vec![0xff, 0xfe, 0x00]),
        (
            "a forecast of the service, not ours",
            fixture("forecast_sao_paulo.json"),
        ),
    ] {
        assert_eq!(decode(&bytes, NOW + 60), None, "{what}");
    }
}

#[test]
fn a_file_of_another_version_is_no_cache_whatever_else_it_holds() {
    for version in [
        json!(0),
        json!(VERSION + 1),
        json!(u32::MAX),
        json!(-1),
        json!("1"),
        json!(null),
        json!(1.5),
    ] {
        let mut value = stored();
        value["version"] = version.clone();
        assert_eq!(decoded(&value, NOW + 60), None, "{version}");
    }
    let mut value = stored();
    value.as_object_mut().unwrap().remove("version");
    assert_eq!(decoded(&value, NOW + 60), None, "no version");
    // a file of an older form that this one cannot read at all
    assert_eq!(decode(br#"{"version":0,"temperature":23}"#, NOW), None);
    // the version it is, with a field it does not know: still read
    let mut value = stored();
    value["more"] = json!("later");
    assert!(decoded(&value, NOW + 60).is_some());
}

#[test]
fn a_part_missing_or_of_the_wrong_kind_is_no_cache() {
    for key in ["fetched_at", "place", "forecast"] {
        let mut value = stored();
        value.as_object_mut().unwrap().remove(key);
        assert_eq!(decoded(&value, NOW + 60), None, "{key} missing");
        let mut value = stored();
        value[key] = json!("x");
        assert_eq!(decoded(&value, NOW + 60), None, "{key} a text");
    }
    let mut value = stored();
    value["forecast"]["now"]["temperature"] = Value::Null;
    assert_eq!(decoded(&value, NOW + 60), None, "no temperature");
}

#[test]
fn a_forecast_that_is_not_sane_is_no_cache() {
    let mut value = stored();
    value["forecast"]["now"]["temperature"] = json!(999.0);
    assert_eq!(decoded(&value, NOW + 60), None, "999 degrees");

    let mut value = stored();
    value["place"]["latitude"] = json!(20000);
    assert_eq!(decoded(&value, NOW + 60), None, "a latitude off the globe");

    let mut value = stored();
    let day = value["forecast"]["days"][0].clone();
    value["forecast"]["days"] = Value::Array(vec![day; 20]);
    assert_eq!(decoded(&value, NOW + 60), None, "twenty days");

    let mut value = stored();
    value["forecast"]["days"][1]["date"] = json!("2020-01-01");
    assert_eq!(decoded(&value, NOW + 60), None, "days out of order");

    let mut value = stored();
    value["forecast"]["days"][0]["date"] = json!("tomorrow");
    assert_eq!(decoded(&value, NOW + 60), None, "a day that is not a date");

    let mut value = stored();
    value["forecast"]["utc_offset_seconds"] = json!(10_000_000);
    assert_eq!(decoded(&value, NOW + 60), None, "an offset no city has");
}

#[test]
fn a_file_over_the_size_a_forecast_needs_is_not_read() {
    let mut text = encode(place(), &forecast(), NOW);
    text.push_str(&" ".repeat(MAX_SIZE));
    assert!(text.len() > MAX_SIZE);
    assert_eq!(decode(text.as_bytes(), NOW + 60), None);
}

#[test]
fn the_cache_is_in_the_cache_folder_of_the_user() {
    let os = |text: &str| Some(OsString::from(text));
    assert_eq!(
        cache::path_in(os("/cache"), os("/home/ana")),
        Some(PathBuf::from("/cache/koema/weather.json"))
    );
    assert_eq!(
        cache::path_in(None, os("/home/ana")),
        Some(PathBuf::from("/home/ana/.cache/koema/weather.json"))
    );
    // an empty or relative XDG_CACHE_HOME is no folder
    for bad in ["", "cache", "./cache", "../cache"] {
        assert_eq!(
            cache::path_in(os(bad), os("/home/ana")),
            Some(PathBuf::from("/home/ana/.cache/koema/weather.json")),
            "{bad:?}"
        );
    }
    assert_eq!(cache::path_in(None, None), None);
    assert_eq!(cache::path_in(os("relative"), None), None);
    assert_eq!(cache::path_in(None, os("")), None);
}
