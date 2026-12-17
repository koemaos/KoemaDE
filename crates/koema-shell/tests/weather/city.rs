//! Finding a city: the question made of what was typed, and the list the answer makes.

use koema_config::weather::City;
use koema_shell::weather::city::{COUNT, MAX_CHARS, parse, query, url};
use serde_json::json;

use crate::fixture;

const BASE: &str = "https://geocoding-api.open-meteo.com/v1/search";

#[test]
fn the_question_is_the_name_the_language_and_how_many() {
    assert_eq!(
        url(BASE, "São Paulo", "pt").as_deref(),
        Some(
            "https://geocoding-api.open-meteo.com/v1/search?name=S%C3%A3o%20Paulo&count=10&language=pt&format=json"
        )
    );
    assert_eq!(
        url(BASE, "Tokyo", "en").as_deref(),
        Some("https://geocoding-api.open-meteo.com/v1/search?name=Tokyo&count=10&language=en&format=json")
    );
}

#[test]
fn what_is_typed_cannot_add_to_the_question() {
    let address = url(BASE, "a&latitude=1#x=y?z+w/%00", "pt").unwrap();
    let query = address.split_once('?').unwrap().1;
    let keys: Vec<&str> = query
        .split('&')
        .map(|pair| pair.split_once('=').unwrap().0)
        .collect();
    assert_eq!(keys, ["name", "count", "language", "format"], "{address}");
    assert!(
        address.starts_with(&format!("{BASE}?name=a%26latitude%3D1%23x%3Dy%3Fz%2Bw%2F%2500&")),
        "{address}"
    );
}

#[test]
fn the_name_is_tidied_and_a_name_too_short_is_not_asked() {
    for (typed, sent) in [
        ("Lisboa", Some("Lisboa")),
        ("  Lisboa  ", Some("Lisboa")),
        ("São   Paulo", Some("São Paulo")),
        ("\tNew\nYork ", Some("New York")),
        ("Rio de Janeiro, Brasil", Some("Rio de Janeiro, Brasil")),
        // two letters are an exact name, as the service has it
        ("Ur", Some("Ur")),
        ("東京", Some("東京")),
        ("L", None),
        ("", None),
        ("   ", None),
        (" a ", None),
        ("\u{3000}x\u{3000}", None),
    ] {
        assert_eq!(query(typed).as_deref(), sent, "{typed:?}");
        assert_eq!(url(BASE, typed, "en").is_some(), sent.is_some(), "{typed:?}");
    }
}

#[test]
fn a_very_long_text_is_cut_and_never_sent_whole() {
    let long = "x".repeat(5000);
    let sent = query(&long).unwrap();
    assert_eq!(sent.chars().count(), MAX_CHARS);
    assert!(url(BASE, &long, "en").unwrap().len() < 300);
    // cut in the middle of a word, no space is left at its end
    let spaced = format!("{} y", "x".repeat(MAX_CHARS - 1));
    assert_eq!(query(&spaced).unwrap(), "x".repeat(MAX_CHARS - 1));
    // letters of more than one byte are not cut in the middle
    let wide = "ã".repeat(300);
    assert_eq!(query(&wide).unwrap().chars().count(), MAX_CHARS);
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

#[test]
fn the_recorded_list_is_read_in_the_order_of_the_service() {
    let cities = parse(&fixture("geocoding_lisboa_pt.json")).unwrap();
    assert_eq!(cities.len(), 3);
    assert_eq!(cities[0], lisbon());
    assert_eq!(cities[0].label(), "Lisboa, Distrito de Lisboa, Portugal");
    assert_eq!(cities[1].country.as_deref(), Some("Moçambique"));
    assert_eq!(cities[1].timezone.as_deref(), Some("Africa/Maputo"));
    // a place with no state or province: none, not an empty one
    assert_eq!(cities[2].region, None);
    assert_eq!(cities[2].label(), "Lisboa, Guiné Equatorial");
}

#[test]
fn the_other_recorded_lists_are_read() {
    let spanish = parse(&fixture("geocoding_sao_paulo_es.json")).unwrap();
    assert_eq!(spanish[0].label(), "São Paulo, Estado de São Paulo, Brasil");
    assert_eq!(spanish[0].timezone.as_deref(), Some("America/Sao_Paulo"));
    let english = parse(&fixture("geocoding_tokyo_en.json")).unwrap();
    // the state is the name again: said once
    assert_eq!(english[0].region.as_deref(), Some("Tokyo"));
    assert_eq!(english[0].label(), "Tokyo, Japan");
    for city in spanish.iter().chain(&english) {
        assert!(city.is_valid(), "{city:?}");
    }
}

#[test]
fn no_city_found_is_an_empty_list_and_not_an_error() {
    assert_eq!(parse(&fixture("geocoding_nothing.json")), Ok(vec![]));
    assert_eq!(parse(br#"{"results":[]}"#), Ok(vec![]));
    assert_eq!(
        parse(br#"{"results":null}"#.as_slice()).map(|list| list.len()),
        Ok(0)
    );
}

#[test]
fn what_is_not_a_list_is_an_error() {
    for bytes in [
        &b""[..],
        b"<html>",
        b"[]",
        b"null",
        br#"{"results":5}"#,
        br#"{"results":[5]}"#,
    ] {
        assert!(parse(bytes).is_err(), "{}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn a_place_with_no_name_or_no_real_coordinates_is_left_out() {
    let good = json!({"name": "Bom", "latitude": 10.0, "longitude": 20.0});
    let text = serde_json::to_vec(&json!({"results": [
        {"latitude": 1.0, "longitude": 2.0},
        {"name": "", "latitude": 1.0, "longitude": 2.0},
        {"name": "  ", "latitude": 1.0, "longitude": 2.0},
        {"name": "Sem latitude", "longitude": 2.0},
        {"name": "Sem longitude", "latitude": 2.0},
        {"name": "Alto", "latitude": 91.0, "longitude": 2.0},
        {"name": "Largo", "latitude": 1.0, "longitude": 181.0},
        {"name": null, "latitude": 1.0, "longitude": 2.0},
        good,
    ]}))
    .unwrap();
    let cities = parse(&text).unwrap();
    assert_eq!(cities.len(), 1);
    assert_eq!(cities[0].name, "Bom");
}

#[test]
fn the_texts_are_trimmed_and_the_ones_that_cannot_be_kept_are_left_out_of_the_city() {
    let text = serde_json::to_vec(&json!({"results": [{
        "name": "  Porto  ", "admin1": " ", "country": " Portugal ", "latitude": 41.15, "longitude": -8.61,
        "timezone": "Europe/Lisbon; rm -rf"
    }]}))
    .unwrap();
    let city = parse(&text).unwrap().remove(0);
    assert_eq!(city.name, "Porto");
    assert_eq!(city.region, None);
    assert_eq!(city.country.as_deref(), Some("Portugal"));
    // a zone that is not a name of the tz database is not carried into the file
    assert_eq!(city.timezone, None);
    // a name too long to be one
    let long = serde_json::to_vec(
        &json!({"results": [{"name": "x".repeat(300), "latitude": 1.0, "longitude": 2.0}]}),
    )
    .unwrap();
    assert_eq!(parse(&long).unwrap(), vec![]);
}

#[test]
fn no_more_than_ten_cities_are_kept() {
    let results: Vec<_> = (0..30)
        .map(|n| json!({"name": format!("Cidade {n}"), "latitude": f64::from(n) / 10.0, "longitude": 1.0}))
        .collect();
    let cities = parse(&serde_json::to_vec(&json!({ "results": results })).unwrap()).unwrap();
    assert_eq!(cities.len(), COUNT);
    assert_eq!(cities[0].name, "Cidade 0");
    assert_eq!(cities[9].name, "Cidade 9");
}
