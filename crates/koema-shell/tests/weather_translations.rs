//! The texts of the weather in English and Spanish, read from the catalogues as `scripts/po.sh mo`
//! compiles them. Its own test program: the language is the process's, and the other tests of the
//! weather are in Portuguese. Without GNU gettext's tools, or the `en_US.UTF-8` locale GNU gettext
//! needs to look at `LANGUAGE`, it says so and passes.

use std::{path::PathBuf, process::Command, time::Duration};

use gettextrs::{LocaleCategory, bind_textdomain_codeset, bindtextdomain, setlocale, textdomain};
use koema_config::weather::Weather;
use koema_shell::weather::{
    condition::Condition,
    forecast::Forecast,
    state::{Problem, State, age_text, retry_text},
    units::System,
};

const FORECAST: &str = r#"{"utc_offset_seconds":-10800,
    "current":{"time":"2026-12-13T06:30","temperature_2m":20.2,"weather_code":61,"is_day":1},
    "daily":{"time":["2026-12-13","2026-12-14"],"weather_code":[61,3]}}"#;

/// Every text of the weather that has words, in the language the process is in now.
fn words() -> Vec<String> {
    let mut texts: Vec<String> = Condition::KNOWN
        .iter()
        .map(|(_, condition)| condition.text())
        .collect();
    texts.push(Condition::Unknown.text());
    for problem in [
        Problem::Unreachable,
        Problem::Timeout,
        Problem::ServiceDown,
        Problem::BadResponse,
        Problem::RateLimited,
    ] {
        texts.push(problem.text());
    }
    let forecast = Forecast::parse(FORECAST.as_bytes()).unwrap();
    let ready = State::Ready {
        forecast: forecast.clone(),
        age: Duration::ZERO,
    };
    for state in [State::NoCity, State::Loading, ready] {
        texts.push(state.short_text(System::Metric));
        texts.push(state.long_text(System::Metric));
    }
    // 2026-12-13 12:00 UTC, in the morning of the 13th in São Paulo
    let now = 1_797_163_200;
    texts.push(forecast.day_label(&forecast.days[0], now));
    texts.push(forecast.day_label(&forecast.days[1], now));
    for seconds in [5, 120, 7200, 3 * 86_400] {
        texts.push(age_text(Duration::from_secs(seconds)));
    }
    for seconds in [30, 300, 3 * 3600] {
        texts.push(retry_text(Duration::from_secs(seconds)));
    }
    // what the file says when it does not read
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("weather-translations");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for file in [
        "[city]\nname = \"X\"\nlatitude = 95\nlongitude = 2\n",
        "[city]\nname = \"X\"\nlongitude = 2\n",
        "units = \"kelvin\"\n",
    ] {
        std::fs::write(folder.join("weather.toml"), file).unwrap();
        texts.extend(
            koema_config::load(&folder, &Weather::default())
                .errors
                .into_iter()
                .map(|error| error.reason),
        );
    }
    texts
}

#[test]
fn the_texts_of_the_weather_are_in_english_and_in_spanish() {
    let root = env!("CARGO_MANIFEST_DIR").to_owned() + "/../..";
    let mo = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("weather-mo");
    let _ = std::fs::remove_dir_all(&mo);
    match Command::new("sh")
        .arg(format!("{root}/scripts/po.sh"))
        .arg("mo")
        .arg(&mo)
        .output()
    {
        Ok(output) if output.status.success() => {}
        other => {
            eprintln!("skipped: the catalogues could not be compiled ({other:?})");
            return;
        }
    }
    // SAFETY: this test program has no other test and starts no thread of its own
    if unsafe { setlocale(LocaleCategory::LcAll, "en_US.UTF-8") }.is_none() {
        eprintln!("skipped: the en_US.UTF-8 locale is not on this machine");
        return;
    }
    bindtextdomain("koema-shell", mo.to_str().unwrap()).unwrap();
    bind_textdomain_codeset("koema-shell", "UTF-8").unwrap();
    textdomain("koema-shell").unwrap();

    let say = |language: &str| {
        // SAFETY: as above
        unsafe { std::env::set_var("LANGUAGE", language) };
        // GNU gettext looks at the language again when the locale changes
        unsafe { setlocale(LocaleCategory::LcAll, "C") };
        unsafe { setlocale(LocaleCategory::LcAll, "en_US.UTF-8") };
        words()
    };

    let portuguese = say("pt_BR");
    assert_eq!(
        portuguese[..4],
        [
            "Céu limpo",
            "Predominantemente limpo",
            "Parcialmente nublado",
            "Nublado"
        ]
    );

    let english = say("en");
    assert_eq!(
        english,
        [
            "Clear sky",
            "Mainly clear",
            "Partly cloudy",
            "Overcast",
            "Fog",
            "Rime fog",
            "Light drizzle",
            "Drizzle",
            "Heavy drizzle",
            "Light freezing drizzle",
            "Heavy freezing drizzle",
            "Light rain",
            "Rain",
            "Heavy rain",
            "Light freezing rain",
            "Heavy freezing rain",
            "Light snow",
            "Snow",
            "Heavy snow",
            "Snow grains",
            "Light rain showers",
            "Rain showers",
            "Heavy rain showers",
            "Light snow showers",
            "Heavy snow showers",
            "Thunderstorm",
            "Thunderstorm with hail",
            "Thunderstorm with heavy hail",
            "Unknown conditions",
            "No connection to the weather service",
            "The weather service took too long to answer",
            "The weather service is down",
            "Invalid response from the weather service",
            "Weather service request limit reached",
            "Weather",
            "Choose a city to see the weather",
            "--°",
            "Fetching the weather…",
            "20°",
            "20° · Light rain",
            "Today",
            "Tomorrow",
            "now",
            "2 min ago",
            "2 h ago",
            "3 d ago",
            "Trying again in 1 min",
            "Trying again in 5 min",
            "Trying again in 3 h",
            "latitude: must be a number from -90 to 90",
            "latitude: the city's latitude is missing",
            "units: must be \"auto\", \"metric\" or \"imperial\"",
        ]
    );

    let spanish = say("es");
    assert_eq!(
        spanish,
        [
            "Cielo despejado",
            "Mayormente despejado",
            "Parcialmente nublado",
            "Nublado",
            "Niebla",
            "Niebla con escarcha",
            "Llovizna ligera",
            "Llovizna",
            "Llovizna intensa",
            "Llovizna helada ligera",
            "Llovizna helada intensa",
            "Lluvia ligera",
            "Lluvia",
            "Lluvia intensa",
            "Lluvia helada ligera",
            "Lluvia helada intensa",
            "Nevada ligera",
            "Nevada",
            "Nevada intensa",
            "Granos de nieve",
            "Chubascos ligeros",
            "Chubascos",
            "Chubascos intensos",
            "Chubascos de nieve ligeros",
            "Chubascos de nieve intensos",
            "Tormenta",
            "Tormenta con granizo",
            "Tormenta con granizo fuerte",
            "Condiciones desconocidas",
            "Sin conexión con el servicio del clima",
            "El servicio del clima tardó demasiado en responder",
            "El servicio del clima está fuera de servicio",
            "Respuesta no válida del servicio del clima",
            "Se alcanzó el límite de consultas al servicio del clima",
            "Clima",
            "Elija una ciudad para ver el clima",
            "--°",
            "Buscando el clima…",
            "20°",
            "20° · Lluvia ligera",
            "Hoy",
            "Mañana",
            "ahora",
            "hace 2 min",
            "hace 2 h",
            "hace 3 d",
            "Nuevo intento en 1 min",
            "Nuevo intento en 5 min",
            "Nuevo intento en 3 h",
            "latitude: debe ser un número de -90 a 90",
            "latitude: falta la latitud de la ciudad",
            "units: debe ser \"auto\", \"metric\" o \"imperial\"",
        ]
    );
}
