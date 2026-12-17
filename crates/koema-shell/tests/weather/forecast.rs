//! The forecast: the question, and the reading of the answer (the recorded ones, and the ones a
//! service that misbehaves could give).

use koema_shell::weather::{
    forecast::{CURRENT, DAILY, DAYS, DAYS_ASKED, Day, Forecast, HOURLY, HOURS, Hour, ParseError, url},
    place::Place,
};
use serde_json::{Value, json};

use crate::{fixture, utc};

fn place(latitude: f64, longitude: f64) -> Place {
    Place::new(latitude, longitude).expect("a place")
}

#[test]
fn the_question_is_one_call_of_fourteen_variables_two_days_and_twenty_four_hours() {
    let address = url("https://api.open-meteo.com/v1/forecast", place(-23.55, -46.63));
    assert_eq!(
        address,
        "https://api.open-meteo.com/v1/forecast?latitude=-23.55&longitude=-46.63\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &hourly=temperature_2m,weather_code,precipitation_probability,is_day\
         &timezone=auto&forecast_days=2&forecast_hours=24"
    );
    // the service counts every variable asked for, whichever the section: fourteen are 1.4 calls
    // against its limits (600 a minute, 5000 an hour, 10000 a day), which are far away
    assert_eq!(CURRENT.len() + DAILY.len() + HOURLY.len(), 14);
    // today and tomorrow are asked for: the Painel shows now, today's highest and lowest and the next
    // 24 hours, which run into tomorrow late in the day; the most days kept stays a week
    assert_eq!((DAYS_ASKED, DAYS, HOURS), (2, 7, 24));
}

#[test]
fn nothing_but_the_place_and_the_fixed_words_is_in_the_question() {
    let address = url("http://127.0.0.1:1/forecast", place(35.6895, 139.69171));
    let query = address.split_once('?').unwrap().1;
    let keys: Vec<&str> = query
        .split('&')
        .map(|pair| pair.split_once('=').unwrap().0)
        .collect();
    assert_eq!(
        keys,
        [
            "latitude",
            "longitude",
            "current",
            "daily",
            "hourly",
            "timezone",
            "forecast_days",
            "forecast_hours"
        ]
    );
    assert!(query.contains("latitude=35.69&longitude=139.69&"), "{query}");
}

#[test]
fn the_place_is_rounded_to_hundredths_whatever_the_file_has() {
    let text = |latitude, longitude| {
        let place = place(latitude, longitude);
        (place.latitude_text(), place.longitude_text())
    };
    for (latitude, longitude, expected) in [
        (-23.5489123, -46.6388111, ("-23.55", "-46.64")),
        (38.72509, -9.1498, ("38.73", "-9.15")),
        (0.0, 0.0, ("0.00", "0.00")),
        // a hair below zero is zero, not "-0.00"
        (-0.004, 0.004, ("0.00", "0.00")),
        (-0.006, 0.006, ("-0.01", "0.01")),
        (51.5, 0.12345678, ("51.50", "0.12")),
        (90.0, 180.0, ("90.00", "180.00")),
        (-90.0, -180.0, ("-90.00", "-180.00")),
        // 89.996 is 90.00 once rounded: still on the globe
        (89.996, -179.999, ("90.00", "-180.00")),
        (7.0, -5.0, ("7.00", "-5.00")),
    ] {
        assert_eq!(
            text(latitude, longitude),
            (expected.0.to_owned(), expected.1.to_owned()),
            "{latitude}, {longitude}"
        );
    }
    // no more than two decimals ever go into the question
    let address = url("http://x/f", place(-23.5489123, -46.6388111));
    for number in ["latitude=-23.55", "longitude=-46.64"] {
        assert!(address.contains(&format!("{number}&")), "{address}");
    }
}

#[test]
fn a_place_that_is_not_on_the_globe_is_none() {
    for (latitude, longitude) in [
        (f64::NAN, 0.0),
        (0.0, f64::NAN),
        (f64::INFINITY, 0.0),
        (0.0, f64::NEG_INFINITY),
        (90.004, 0.0),
        (-91.0, 0.0),
        (0.0, 180.5),
        (0.0, -181.0),
        (1e308, 1e308),
    ] {
        assert_eq!(Place::new(latitude, longitude), None, "{latitude}, {longitude}");
    }
}

fn now_of(forecast: &Forecast) -> (Option<u16>, bool, f64, Option<f64>, Option<u8>, Option<f64>) {
    let now = &forecast.now;
    (
        now.code,
        now.night,
        now.temperature,
        now.feels_like,
        now.humidity,
        now.wind,
    )
}

#[test]
fn the_recorded_answer_for_a_city_by_day_is_read() {
    let forecast = Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap();
    assert_eq!(
        now_of(&forecast),
        (Some(1), false, 20.2, Some(23.4), Some(96), Some(2.2))
    );
    assert_eq!(forecast.now.time, "2026-12-13T06:30");
    assert_eq!(forecast.utc_offset_seconds, Some(-10800));
    assert_eq!(forecast.days.len(), 7);
    assert_eq!(
        forecast.days[0],
        Day {
            date: "2026-12-13".into(),
            code: Some(95),
            max: Some(28.8),
            min: Some(19.2),
            rain_chance: Some(84),
        }
    );
    assert_eq!(forecast.days[6].date, "2026-12-19");
    assert_eq!(forecast.days[6].rain_chance, Some(60));
    assert_eq!(forecast.now.condition().text(), "Predominantemente limpo");
    assert_eq!(forecast.now.icon(), "weather-few-clouds-symbolic");
    assert_eq!(forecast.days[0].icon(), "weather-storm-symbolic");
}

#[test]
fn the_recorded_answer_for_a_city_by_night_has_the_night_icon() {
    let forecast = Forecast::parse(&fixture("forecast_tokyo_night.json")).unwrap();
    assert!(forecast.now.night);
    assert_eq!(forecast.now.code, Some(51));
    assert_eq!(forecast.now.icon(), "weather-showers-scattered-symbolic");
    assert_eq!(forecast.utc_offset_seconds, Some(32400));
    // a day's icon is the day's, whatever the hour
    assert_eq!(forecast.days[2].code, Some(2));
    assert_eq!(forecast.days[2].icon(), "weather-few-clouds-symbolic");
}

#[test]
fn the_recorded_answer_of_a_third_city_is_read() {
    let forecast = Forecast::parse(&fixture("forecast_new_york.json")).unwrap();
    assert_eq!(forecast.days.len(), 7);
    assert!(forecast.utc_offset_seconds.is_some());
    assert!(forecast.now.humidity.is_some() && forecast.now.wind.is_some());
}

/// The numbers of a made-up answer: "now" and "daily" as the service writes them.
fn current() -> Value {
    json!({"time": "2026-12-13T06:30", "interval": 900, "temperature_2m": 20.2, "apparent_temperature": 23.4,
           "relative_humidity_2m": 96, "wind_speed_10m": 2.2, "weather_code": 1, "is_day": 1})
}

fn daily() -> Value {
    json!({"time": ["2026-12-13", "2026-12-14", "2026-12-15"], "weather_code": [95, 51, 3],
           "temperature_2m_max": [28.8, 32.0, 30.5], "temperature_2m_min": [19.2, 20.3, 18.0],
           "precipitation_probability_max": [84, 37, 0]})
}

fn answer(current: Value, daily: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"utc_offset_seconds": -10800, "current": current, "daily": daily})).unwrap()
}

fn with(mut base: Value, key: &str, value: Value) -> Value {
    base[key] = value;
    base
}

fn parse(current: Value, daily: Value) -> Forecast {
    Forecast::parse(&answer(current, daily)).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn a_missing_or_null_piece_is_only_not_shown() {
    for key in [
        "apparent_temperature",
        "relative_humidity_2m",
        "wind_speed_10m",
        "weather_code",
    ] {
        let mut missing = current();
        missing.as_object_mut().unwrap().remove(key);
        for read in [
            parse(missing, daily()),
            parse(with(current(), key, Value::Null), daily()),
        ] {
            assert_eq!(read.now.temperature, 20.2, "{key}");
            let shown = (
                read.now.feels_like,
                read.now.humidity,
                read.now.wind,
                read.now.code,
            );
            let all = (Some(23.4), Some(96), Some(2.2), Some(1));
            let expected = match key {
                "apparent_temperature" => (None, all.1, all.2, all.3),
                "relative_humidity_2m" => (all.0, None, all.2, all.3),
                "wind_speed_10m" => (all.0, all.1, None, all.3),
                _ => (all.0, all.1, all.2, None),
            };
            assert_eq!(shown, expected, "{key}");
        }
    }
    // no weather code is a condition that is not known
    let read = parse(with(current(), "weather_code", Value::Null), daily());
    assert_eq!(read.now.condition().text(), "Condição desconhecida");
}

#[test]
fn a_number_out_of_range_is_not_shown_and_a_temperature_that_is_not_one_is_an_error() {
    for (key, value) in [
        ("relative_humidity_2m", json!(130)),
        ("relative_humidity_2m", json!(-5)),
        ("wind_speed_10m", json!(-3.0)),
        ("wind_speed_10m", json!(900)),
        ("apparent_temperature", json!(200)),
        ("apparent_temperature", json!(-400)),
        ("weather_code", json!(100)),
        ("weather_code", json!(-1)),
        ("weather_code", json!(3.5)),
    ] {
        let read = parse(with(current(), key, value.clone()), daily());
        let absent = match key {
            "relative_humidity_2m" => read.now.humidity.is_none(),
            "wind_speed_10m" => read.now.wind.is_none(),
            "apparent_temperature" => read.now.feels_like.is_none(),
            _ => read.now.code.is_none(),
        };
        assert!(absent, "{key} = {value} was kept");
        assert_eq!(read.now.temperature, 20.2);
    }
    for value in [json!(null), json!(999), json!(-150), json!(70.5), json!(-100.5)] {
        assert_eq!(
            Forecast::parse(&answer(with(current(), "temperature_2m", value.clone()), daily())),
            Err(ParseError::NoTemperature),
            "{value}"
        );
    }
    let mut none = current();
    none.as_object_mut().unwrap().remove("temperature_2m");
    assert_eq!(
        Forecast::parse(&answer(none, daily())),
        Err(ParseError::NoTemperature)
    );
    // the edges of what a day can be are kept
    assert_eq!(
        parse(with(current(), "temperature_2m", json!(-89.2)), daily())
            .now
            .temperature,
        -89.2
    );
    assert_eq!(
        parse(with(current(), "relative_humidity_2m", json!(100)), daily())
            .now
            .humidity,
        Some(100)
    );
    assert_eq!(
        parse(with(current(), "relative_humidity_2m", json!(0)), daily())
            .now
            .humidity,
        Some(0)
    );
    assert_eq!(
        parse(with(current(), "wind_speed_10m", json!(0)), daily())
            .now
            .wind,
        Some(0.0)
    );
    // a humidity that has a fraction is a whole number
    assert_eq!(
        parse(with(current(), "relative_humidity_2m", json!(96.6)), daily())
            .now
            .humidity,
        Some(97)
    );
}

#[test]
fn night_is_what_the_service_says_and_day_when_it_says_nothing() {
    assert!(!parse(with(current(), "is_day", json!(1)), daily()).now.night);
    assert!(parse(with(current(), "is_day", json!(0)), daily()).now.night);
    assert!(!parse(with(current(), "is_day", Value::Null), daily()).now.night);
    let mut missing = current();
    missing.as_object_mut().unwrap().remove("is_day");
    assert!(!parse(missing, daily()).now.night);
}

#[test]
fn a_day_with_pieces_missing_is_shown_with_the_pieces_it_has() {
    let shorter = json!({"time": ["2026-12-13", "2026-12-14", "2026-12-15"], "weather_code": [95],
                         "temperature_2m_max": [28.8, null], "temperature_2m_min": [],
                         "precipitation_probability_max": [84, 37, null, 99]});
    let read = parse(current(), shorter);
    assert_eq!(
        read.days,
        [
            Day {
                date: "2026-12-13".into(),
                code: Some(95),
                max: Some(28.8),
                min: None,
                rain_chance: Some(84)
            },
            Day {
                date: "2026-12-14".into(),
                code: None,
                max: None,
                min: None,
                rain_chance: Some(37)
            },
            Day {
                date: "2026-12-15".into(),
                code: None,
                max: None,
                min: None,
                rain_chance: None
            },
        ]
    );
    // no days at all is still the weather of now
    assert_eq!(parse(current(), json!({})).days, []);
    assert_eq!(parse(current(), json!({"time": []})).days, []);
    let mut no_daily: Value = serde_json::from_slice(&answer(current(), daily())).unwrap();
    no_daily.as_object_mut().unwrap().remove("daily");
    assert_eq!(
        Forecast::parse(&serde_json::to_vec(&no_daily).unwrap())
            .unwrap()
            .days,
        []
    );
}

#[test]
fn a_day_that_is_out_of_range_loses_the_number_and_a_bad_date_loses_the_day() {
    let daily = json!({"time": ["2026-12-13", "not a date", "2026-12-15", "2026-12-15", "2026-12-14", null, "2026-13-01", "2026-12-32", "2026-12-16"],
                       "weather_code": [95, 1, 2, 3, 4, 5, 6, 7, 61],
                       "temperature_2m_max": [999, 1, 30.5, 1, 1, 1, 1, 1, -200],
                       "temperature_2m_min": [19.2, 1, -100.5, 1, 1, 1, 1, 1, 10],
                       "precipitation_probability_max": [101, 1, 50, 1, 1, 1, 1, 1, -1]});
    let read = parse(current(), daily);
    // in order and once each: a date that does not come after the one before is not kept
    assert_eq!(
        read.days,
        [
            Day {
                date: "2026-12-13".into(),
                code: Some(95),
                max: None,
                min: Some(19.2),
                rain_chance: None
            },
            Day {
                date: "2026-12-15".into(),
                code: Some(2),
                max: Some(30.5),
                min: None,
                rain_chance: Some(50)
            },
            Day {
                date: "2026-12-16".into(),
                code: Some(61),
                max: None,
                min: Some(10.0),
                rain_chance: None
            },
        ]
    );
}

#[test]
fn no_more_than_seven_days_are_kept() {
    let dates: Vec<String> = (1..=16).map(|day| format!("2026-12-{day:02}")).collect();
    let read = parse(current(), json!({"time": dates}));
    assert_eq!(read.days.len(), 7);
    assert_eq!(read.days[6].date, "2026-12-07");
}

#[test]
fn the_offset_of_the_city_is_kept_when_it_is_believable() {
    let with_offset = |offset: Value| {
        let text = serde_json::to_vec(
            &json!({"utc_offset_seconds": offset, "current": current(), "daily": daily()}),
        )
        .unwrap();
        Forecast::parse(&text).unwrap().utc_offset_seconds
    };
    assert_eq!(with_offset(json!(19800)), Some(19800));
    assert_eq!(with_offset(json!(-43200)), Some(-43200));
    assert_eq!(with_offset(json!(50400)), Some(50400));
    assert_eq!(with_offset(json!(100000)), None);
    assert_eq!(with_offset(json!(-100000)), None);
    assert_eq!(with_offset(json!(null)), None);
    let text = serde_json::to_vec(&json!({"current": current(), "daily": daily()})).unwrap();
    assert_eq!(Forecast::parse(&text).unwrap().utc_offset_seconds, None);
}

#[test]
fn what_is_not_a_forecast_is_an_error_and_never_a_panic() {
    for (what, bytes) in [
        ("empty", b"".to_vec()),
        ("not json", b"<html>502 Bad Gateway</html>".to_vec()),
        ("cut", br#"{"current":{"temperature_2m":2"#.to_vec()),
        ("an array", b"[]".to_vec()),
        ("null", b"null".to_vec()),
        ("a number", b"5".to_vec()),
        ("an empty object", b"{}".to_vec()),
        ("no current", br#"{"daily":{"time":["2026-12-13"]}}"#.to_vec()),
        ("current is null", br#"{"current":null}"#.to_vec()),
        ("current is a list", br#"{"current":[1,2]}"#.to_vec()),
        (
            "a number that is a text",
            br#"{"current":{"temperature_2m":"warm"}}"#.to_vec(),
        ),
        (
            "a number too big",
            br#"{"current":{"temperature_2m":1e400}}"#.to_vec(),
        ),
        ("bytes", vec![0xff, 0xfe, 0x00, 0x12]),
    ] {
        assert!(Forecast::parse(&bytes).is_err(), "{what}");
    }
    // the service saying why not
    let error = Forecast::parse(&fixture("forecast_error_400.json")).unwrap_err();
    assert_eq!(
        error,
        ParseError::Service("Latitude must be in range of -90 to 90°. Given: 999.0.".into())
    );
    assert_eq!(
        Forecast::parse(br#"{"error":true}"#),
        Err(ParseError::Service(String::new()))
    );
}

#[test]
fn a_forecast_goes_through_the_cache_form_and_back_unchanged() {
    let forecast = Forecast::parse(&fixture("forecast_tokyo_night.json")).unwrap();
    let text = serde_json::to_string(&forecast).unwrap();
    assert_eq!(serde_json::from_str::<Forecast>(&text).unwrap(), forecast);
}

#[test]
fn the_citys_today_is_the_citys_date_and_the_days_before_it_are_dropped() {
    let forecast = Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap();
    // São Paulo, three hours behind UTC; its days start at the 13th
    let first = |now: i64| forecast.upcoming(now).first().map(|day| day.date.clone());
    let today = |now: i64| forecast.today(now);
    // the morning of the 13th
    assert_eq!(today(utc(2026, 12, 13, 9, 44, 3)).as_deref(), Some("2026-12-13"));
    assert_eq!(forecast.upcoming(utc(2026, 12, 13, 9, 44, 3)).len(), 7);
    // 02:59:59 in São Paulo is still the 13th by the second; the 14th begins at 03:00:00 UTC
    assert_eq!(today(utc(2026, 12, 14, 2, 59, 59)).as_deref(), Some("2026-12-13"));
    assert_eq!(today(utc(2026, 12, 14, 3, 0, 0)).as_deref(), Some("2026-12-14"));
    assert_eq!(first(utc(2026, 12, 14, 3, 0, 0)).as_deref(), Some("2026-12-14"));
    assert_eq!(forecast.upcoming(utc(2026, 12, 14, 3, 0, 0)).len(), 6);
    // five days later
    assert_eq!(first(utc(2026, 12, 18, 15, 0, 0)).as_deref(), Some("2026-12-18"));
    // after the last day there is nothing, and nothing panics
    assert_eq!(forecast.upcoming(utc(2026, 12, 20, 3, 0, 0)), &[] as &[Day]);
    assert_eq!(forecast.upcoming(utc(2030, 1, 1, 0, 0, 0)), &[] as &[Day]);
    // before the first day: all of them
    assert_eq!(forecast.upcoming(utc(2026, 12, 1, 0, 0, 0)).len(), 7);
    // a clock that is nonsense is not a reason to stop
    for now in [i64::MIN, i64::MAX, 0, -1] {
        let _ = forecast.upcoming(now);
        let _ = forecast.day_label(&forecast.days[0], now);
    }
}

#[test]
fn a_city_east_of_greenwich_turns_its_day_before_utc_does() {
    let forecast = Forecast::parse(&fixture("forecast_tokyo_night.json")).unwrap();
    // Tokyo is nine hours ahead: 15:00 UTC of the 13th is midnight of the 14th there
    assert_eq!(
        forecast.today(utc(2026, 12, 13, 14, 59, 59)).as_deref(),
        Some("2026-12-13")
    );
    assert_eq!(
        forecast.today(utc(2026, 12, 13, 15, 0, 0)).as_deref(),
        Some("2026-12-14")
    );
    assert_eq!(
        forecast.upcoming(utc(2026, 12, 13, 15, 0, 0))[0].date,
        "2026-12-14"
    );
}

#[test]
fn without_the_offset_every_day_is_shown() {
    let text = serde_json::to_vec(&json!({"current": current(), "daily": daily()})).unwrap();
    let forecast = Forecast::parse(&text).unwrap();
    assert_eq!(forecast.today(utc(2026, 12, 13, 9, 0, 0)), None);
    assert_eq!(forecast.upcoming(utc(2030, 1, 1, 0, 0, 0)).len(), 3);
}

#[test]
fn a_day_is_labelled_today_tomorrow_or_by_its_weekday() {
    let forecast = Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap();
    let now = utc(2026, 12, 13, 9, 44, 3);
    let labels: Vec<String> = forecast
        .days
        .iter()
        .map(|day| forecast.day_label(day, now))
        .collect();
    assert_eq!(&labels[..2], ["Hoje", "Amanhã"]);
    // the others are the weekday, abbreviated: Mon to Sun in the C locale (the 15th is a Tuesday)
    assert_eq!(labels[2], "Tue");
    assert_eq!(labels[6], "Sat");
    // a day the next morning: the one that was tomorrow is today
    let later = utc(2026, 12, 14, 12, 0, 0);
    assert_eq!(forecast.day_label(&forecast.days[1], later), "Hoje");
    assert_eq!(forecast.day_label(&forecast.days[2], later), "Amanhã");
    // yesterday and the like keep the weekday (the 13th is a Sunday)
    assert_eq!(forecast.day_label(&forecast.days[0], later), "Sun");
}

/// `count` hours of a made-up answer, the first at `first` o'clock of the 13th and the rest
/// after it (past midnight, the 14th), as the service writes them: night from 20h to 5h.
fn hourly(first: u32, count: u32) -> Value {
    let at = |index: u32| {
        let hour = first + index;
        (hour / 24, hour % 24)
    };
    let times: Vec<String> = (0..count)
        .map(|index| {
            let (day, hour) = at(index);
            format!("2026-12-{:02}T{hour:02}:00", 13 + day)
        })
        .collect();
    let day = |hour: u32| u32::from((6..20).contains(&hour));
    json!({
        "time": times,
        "temperature_2m": (0..count).map(|i| f64::from(at(i).1) + 10.5).collect::<Vec<_>>(),
        "weather_code": (0..count).map(|i| [0, 1, 2, 3, 61, 95][(at(i).1 % 6) as usize]).collect::<Vec<_>>(),
        "precipitation_probability": (0..count).map(|i| at(i).1 * 4).collect::<Vec<_>>(),
        "is_day": (0..count).map(|i| day(at(i).1)).collect::<Vec<_>>(),
    })
}

fn answer_with_hours(hourly: Value) -> Forecast {
    let text = serde_json::to_vec(&json!({
        "utc_offset_seconds": -10800, "current": current(), "daily": daily(), "hourly": hourly
    }))
    .unwrap();
    Forecast::parse(&text).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn the_twenty_four_hours_are_read_from_the_hour_of_now() {
    let forecast = answer_with_hours(hourly(6, 24));
    assert_eq!(forecast.hours.len(), 24);
    assert_eq!(
        forecast.hours[0],
        Hour {
            time: "2026-12-13T06:00".into(),
            code: Some(0),
            night: false,
            temperature: Some(16.5),
            rain_chance: Some(24),
        }
    );
    // 22h of the 13th: the night, and a stormy code
    let late = &forecast.hours[16];
    assert_eq!(late.time, "2026-12-13T22:00");
    assert_eq!((late.night, late.code), (true, Some(61)));
    assert_eq!(forecast.hours[23].time, "2026-12-14T05:00");
    // the icon of an hour is the one for its own light
    assert_eq!(forecast.hours[0].icon(), "weather-clear-symbolic");
    assert_eq!(forecast.hours[14].time, "2026-12-13T20:00");
    assert_eq!(forecast.hours[14].icon(), "weather-few-clouds-night-symbolic");
    let clear_night = Hour {
        night: true,
        ..forecast.hours[0].clone()
    };
    assert_eq!(clear_night.icon(), "weather-clear-night-symbolic");
    assert_eq!(forecast.hours[0].condition().text(), "Céu limpo");
}

#[test]
fn an_answer_without_hours_has_none_and_is_still_a_forecast() {
    // the recordings from before the hours, and a made-up one with the section empty or wrong
    assert_eq!(
        Forecast::parse(&fixture("forecast_sao_paulo.json"))
            .unwrap()
            .hours,
        []
    );
    assert_eq!(answer_with_hours(json!({})).hours, []);
    assert_eq!(answer_with_hours(json!({"time": []})).hours, []);
    assert_eq!(answer_with_hours(Value::Null).hours, []);
    // and a cache written before the hours is read, with none
    let old = Forecast::parse(&fixture("forecast_tokyo_night.json")).unwrap();
    let mut text: Value = serde_json::to_value(&old).unwrap();
    text.as_object_mut().unwrap().remove("hours");
    let read: Forecast = serde_json::from_value(text).unwrap();
    assert_eq!(read, old);
}

#[test]
fn a_service_that_gives_the_whole_week_hourly_still_gives_the_hours_from_now() {
    // 168 hours from midnight, as the service does without `forecast_hours`: now is 06:30
    let forecast = answer_with_hours(hourly(0, 168));
    assert_eq!(forecast.hours.len(), 24);
    assert_eq!(forecast.hours[0].time, "2026-12-13T06:00");
    assert_eq!(forecast.hours[23].time, "2026-12-14T05:00");
    // the hour before the one of now is gone, the one of now is not
    let all = answer_with_hours(hourly(5, 3));
    let times: Vec<&str> = all.hours.iter().map(|hour| hour.time.as_str()).collect();
    assert_eq!(times, ["2026-12-13T06:00", "2026-12-13T07:00"]);
    // fewer than twenty-four are as many as there are
    assert_eq!(answer_with_hours(hourly(6, 5)).hours.len(), 5);
}

/// An answer of two days, as the question asks for them, whose now is `time`.
fn two_days_answer_at(time: &str) -> Forecast {
    let mut now = current();
    now["time"] = json!(time);
    let text = serde_json::to_vec(&json!({
        "utc_offset_seconds": -10800, "current": now, "daily": daily(), "hourly": hourly(0, 48)
    }))
    .unwrap();
    Forecast::parse(&text).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn late_in_the_day_the_two_days_asked_for_still_give_the_twenty_four_hours_from_now() {
    // 48 hours from midnight, as two days are, with now at 23:30: the hour of now and the 23 of
    // tomorrow, which a single day would not have
    let forecast = two_days_answer_at("2026-12-13T23:30");
    assert_eq!(forecast.hours.len(), 24);
    assert_eq!(forecast.hours[0].time, "2026-12-13T23:00");
    assert_eq!(forecast.hours[23].time, "2026-12-14T22:00");
    // the first minute of the day and the last hour of it, the same
    let early = two_days_answer_at("2026-12-13T00:05");
    assert_eq!(early.hours[0].time, "2026-12-13T00:00");
    assert_eq!(early.hours[23].time, "2026-12-13T23:00");
}

#[test]
fn an_hour_that_is_out_of_range_loses_the_number_and_a_bad_time_loses_the_hour() {
    let hours = json!({
        "time": ["2026-12-13T06:00", "soon", "2026-12-13T07:00", "2026-12-13T07:00", "2026-12-13T06:00",
                 null, "2026-12-13T25:00", "2026-12-13T08:00", "2026-12-13T09:00", "2026-12-13T10:00"],
        "temperature_2m": [150, 1, 20.5, 1, 1, 1, 1, null, -120, 18.0],
        "weather_code": [61, 1, 200, 1, 1, 1, 1, 2, 3, 1.5],
        "precipitation_probability": [101, 1, 50, 1, 1, 1, 1, 10, 20, -1],
        "is_day": [1, 1, 0, 1, 1, 1, 1, 1, 1, null],
    });
    let read = answer_with_hours(hours);
    let hour = |time: &str, code, night, temperature, rain_chance| Hour {
        time: time.into(),
        code,
        night,
        temperature,
        rain_chance,
    };
    // in order and once each; a number the Earth does not have is not shown
    assert_eq!(
        read.hours,
        [
            hour("2026-12-13T06:00", Some(61), false, None, None),
            hour("2026-12-13T07:00", None, true, Some(20.5), Some(50)),
            hour("2026-12-13T08:00", Some(2), false, None, Some(10)),
            hour("2026-12-13T09:00", Some(3), false, None, Some(20)),
            hour("2026-12-13T10:00", None, false, Some(18.0), None),
        ]
    );
}

#[test]
fn no_more_than_twenty_four_hours_are_kept() {
    let read = answer_with_hours(hourly(6, 100));
    assert_eq!(read.hours.len(), 24);
}

#[test]
fn the_hours_that_are_past_are_dropped_and_the_first_is_now() {
    let forecast = answer_with_hours(hourly(6, 24));
    // São Paulo is three hours behind UTC: 09:44 UTC is 06:44 there, the hour of 06:00
    let at = utc(2026, 12, 13, 9, 44, 3);
    assert_eq!(forecast.upcoming_hours(at).len(), 24);
    assert_eq!(forecast.hour_label(&forecast.hours[0], at), "Agora");
    assert_eq!(forecast.hour_label(&forecast.hours[1], at), "07:00");
    // three hours later the first three are gone, and the first that is left is now
    let later = utc(2026, 12, 13, 12, 5, 0);
    let left = forecast.upcoming_hours(later);
    assert_eq!(left.len(), 21);
    assert_eq!(left[0].time, "2026-12-13T09:00");
    assert_eq!(forecast.hour_label(&left[0], later), "Agora");
    // a day later there is nothing, and nothing panics
    assert_eq!(
        forecast.upcoming_hours(utc(2026, 12, 15, 12, 0, 0)),
        &[] as &[Hour]
    );
    // before the first: all of them, none of them now
    assert_eq!(forecast.upcoming_hours(utc(2026, 12, 1, 0, 0, 0)).len(), 24);
    assert_eq!(
        forecast.hour_label(&forecast.hours[0], utc(2026, 12, 1, 0, 0, 0)),
        "06:00"
    );
    for now in [i64::MIN, i64::MAX, 0, -1] {
        let _ = forecast.upcoming_hours(now);
        let _ = forecast.hour_label(&forecast.hours[0], now);
    }
}

#[test]
fn without_the_offset_every_hour_is_shown() {
    let text = serde_json::to_vec(&json!({"current": current(), "daily": daily(), "hourly": hourly(6, 24)}))
        .unwrap();
    let forecast = Forecast::parse(&text).unwrap();
    assert_eq!(forecast.upcoming_hours(utc(2030, 1, 1, 0, 0, 0)).len(), 24);
    assert_eq!(
        forecast.hour_label(&forecast.hours[0], utc(2026, 12, 13, 9, 0, 0)),
        "06:00"
    );
}

#[test]
fn a_cache_with_hours_that_are_not_sane_is_not_taken() {
    let sane = answer_with_hours(hourly(6, 24));
    assert!(sane.is_sane());
    let broken = |change: &dyn Fn(&mut Forecast)| {
        let mut forecast = sane.clone();
        change(&mut forecast);
        forecast.is_sane()
    };
    assert!(!broken(&|f| f.hours.reverse()));
    assert!(!broken(&|f| f.hours[3].time = "yesterday".into()));
    assert!(!broken(&|f| f.hours[3].temperature = Some(900.0)));
    assert!(!broken(&|f| f.hours.extend(f.hours.clone())));
    assert!(broken(&|f| f.hours.clear()));
}
