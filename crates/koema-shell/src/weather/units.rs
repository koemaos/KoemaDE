//! The units the weather is shown in. Every number is asked of the service, kept and cached in
//! the metric system (°C, km/h); the choice of units only decides how one is written, so
//! changing it asks for nothing and the cache has one form.

use koema_config::weather::Units;

/// The system a number is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// °C and km/h.
    Metric,
    /// °F and mph.
    Imperial,
}

/// The regions whose people read °F and mph: the United States and its territories, and the few
/// countries that keep the same customary units.
const IMPERIAL_REGIONS: [&str; 12] = [
    "US", "PR", "GU", "VI", "AS", "MP", "BS", "BZ", "KY", "PW", "LR", "MH",
];

/// The system a locale name such as `en_US.UTF-8` or `es_US` is for: imperial where its region
/// is one of [`IMPERIAL_REGIONS`], metric everywhere else and for a locale with no region.
pub fn of_locale(locale: &str) -> System {
    let region = locale
        .split(['.', '@'])
        .next()
        .and_then(|name| name.split_once('_'))
        .map(|(_, region)| region);
    match region {
        Some(region) if IMPERIAL_REGIONS.contains(&region) => System::Imperial,
        _ => System::Metric,
    }
}

/// The system to write in: the one the configuration fixes, or else the locale's
/// ([`session_measurement_locale`]; none is metric).
pub fn resolve(setting: Units, locale: Option<&str>) -> System {
    match setting {
        Units::Metric => System::Metric,
        Units::Imperial => System::Imperial,
        Units::Auto => locale.map_or(System::Metric, of_locale),
    }
}

/// The locale that says the units of measure, picked as the C library picks a category's: `LC_ALL`,
/// then `LC_MEASUREMENT`, then `LANG`, an empty one being unset. The list of languages
/// (`LANGUAGE`) is not part of it: it orders the translations of the person's preference, and an
/// English reader in Brazil keeps the units of the region.
pub fn measurement_locale(
    all: Option<&str>,
    measurement: Option<&str>,
    lang: Option<&str>,
) -> Option<String> {
    [all, measurement, lang]
        .into_iter()
        .flatten()
        .find(|locale| !locale.is_empty())
        .map(str::to_owned)
}

/// [`measurement_locale`] of the environment of this process.
pub fn session_measurement_locale() -> Option<String> {
    let var = |name| std::env::var(name).ok();
    measurement_locale(
        var("LC_ALL").as_deref(),
        var("LC_MEASUREMENT").as_deref(),
        var("LANG").as_deref(),
    )
}

/// The session's language, as GLib reads it from the environment (`LANGUAGE`, `LC_ALL`,
/// `LC_MESSAGES`, `LANG`): the first name that is not the C locale, such as `pt_BR.UTF-8`.
pub fn session_locale() -> Option<String> {
    glib::language_names()
        .into_iter()
        .map(|name| name.to_string())
        .find(|name| name != "C" && !name.starts_with("C."))
}

/// The two or three letters of the language of `locale` (`pt` of `pt_BR.UTF-8`), in lower case
/// as the service that finds cities wants them; English when there is none.
pub fn language_code(locale: Option<&str>) -> String {
    locale
        .and_then(|locale| locale.split(['_', '.', '@', '-']).next())
        .map(str::to_ascii_lowercase)
        .filter(|code| (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase()))
        .unwrap_or_else(|| "en".to_owned())
}

/// A temperature in °C as a whole number of the system's degrees: -0 is 0.
pub fn degrees(celsius: f64, system: System) -> i32 {
    let value = match system {
        System::Metric => celsius,
        System::Imperial => celsius * 9.0 / 5.0 + 32.0,
    };
    value.round() as i32
}

/// "23°": a temperature in °C written in the system's degrees, with no letter, for the Widget.
pub fn temperature_text(celsius: f64, system: System) -> String {
    format!("{}°", degrees(celsius, system))
}

/// "°C" or "°F", for a place that writes the number apart from its unit.
pub fn temperature_unit(system: System) -> &'static str {
    match system {
        System::Metric => "°C",
        System::Imperial => "°F",
    }
}

/// "12 km/h" or "7 mph": a speed in km/h, rounded, with its unit.
pub fn speed_text(kmh: f64, system: System) -> String {
    match system {
        System::Metric => format!("{} km/h", kmh.round() as u32),
        System::Imperial => format!("{} mph", (kmh * 0.621_371).round() as u32),
    }
}

/// "65%".
pub fn percent_text(percent: u8) -> String {
    format!("{percent}%")
}
