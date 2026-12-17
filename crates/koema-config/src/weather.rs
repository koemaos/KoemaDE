//! `weather.toml`: the city of the weather Widget and the units it shows. There is no city until
//! the person chooses one, and nothing is asked of any service before that.
//!
//! ```toml
//! units = "auto"            # or "metric" (°C, km/h) or "imperial" (°F, mph)
//!
//! [city]
//! name = "Lisboa"
//! region = "Distrito de Lisboa"
//! country = "Portugal"
//! latitude = 38.72509
//! longitude = -9.1498
//! timezone = "Europe/Lisbon"
//! ```
//!
//! A city is its name, its two coordinates and nothing less: a `[city]` with one of them missing
//! is no city (and an error to show), and one with a value that is not valid keeps the city that
//! was in force, whole, never a name with another city's coordinates.

use std::path::Path;

use gettextrs::gettext;
use toml_edit::{Item, Table, value};

use crate::{FileError, Key, Model, Rejected};

/// A place the weather is for, as the service that finds cities describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct City {
    pub name: String,
    /// The state, province or the like; none when the service has none.
    pub region: Option<String>,
    pub country: Option<String>,
    /// In degrees, from -90 to 90.
    pub latitude: f64,
    /// In degrees, from -180 to 180.
    pub longitude: f64,
    /// A tz database name such as `Europe/Lisbon`.
    pub timezone: Option<String>,
}

impl City {
    /// The name with the region (when it is not the name again) and the country, for a list:
    /// "São Paulo, São Paulo, Brasil" is written "São Paulo, Brasil".
    pub fn label(&self) -> String {
        let mut parts = vec![self.name.as_str()];
        parts.extend(self.region.as_deref().filter(|region| *region != self.name));
        parts.extend(self.country.as_deref());
        parts.join(", ")
    }

    /// Whether the file would read it back as it is: a name, texts of a sane length, a zone that
    /// is a tz database name, and coordinates that are real places on the globe.
    pub fn is_valid(&self) -> bool {
        let text = |text: &Option<String>| text.as_deref().is_none_or(is_text);
        is_text(&self.name)
            && text(&self.region)
            && text(&self.country)
            && self.timezone.as_deref().is_none_or(is_zone)
            && self.latitude.is_finite()
            && self.longitude.is_finite()
            && (-90.0..=90.0).contains(&self.latitude)
            && (-180.0..=180.0).contains(&self.longitude)
    }

    /// The city with its texts trimmed, an optional one that is empty, too long or (the zone)
    /// not a tz name left out, and the name and coordinates checked; none when those are not
    /// right. For a city a service described, which may carry anything.
    pub fn cleaned(self) -> Option<City> {
        let optional = |text: Option<String>| {
            text.map(|text| text.trim().to_owned())
                .filter(|text| is_text(text))
        };
        let city = City {
            name: self.name.trim().to_owned(),
            region: optional(self.region),
            country: optional(self.country),
            timezone: optional(self.timezone).filter(|zone| is_zone(zone)),
            ..self
        };
        city.is_valid().then_some(city)
    }
}

/// A text with something in it, not too long, and no white space at its ends.
fn is_text(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && text.chars().count() <= LONGEST_TEXT
}

/// A tz database name: letters, digits and the few marks they use, not long.
fn is_zone(zone: &str) -> bool {
    is_text(zone)
        && zone.len() <= 64
        && zone
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '+' | '-'))
}

/// What the Widget shows: °C and km/h, or °F and mph.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    /// The system's language and region say which.
    #[default]
    Auto,
    Metric,
    Imperial,
}

impl Units {
    /// Each choice as the file writes it.
    pub const VALUES: [(Units, &'static str); 3] = [
        (Units::Auto, "auto"),
        (Units::Metric, "metric"),
        (Units::Imperial, "imperial"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(units, _)| *units == self)
            .expect("every choice")
            .1
    }
}

/// The longest text of a name, region or country that is believed.
const LONGEST_TEXT: usize = 200;

/// What `weather.toml` says. The city is in parts, as the file keeps it; [`Weather::city`] is the
/// city when the parts make one.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Weather {
    name: String,
    region: Option<String>,
    country: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    timezone: Option<String>,
    pub units: Units,
}

impl Weather {
    /// The city chosen; none when the file has none.
    pub fn city(&self) -> Option<City> {
        let city = City {
            name: self.name.clone(),
            region: self.region.clone(),
            country: self.country.clone(),
            latitude: self.latitude?,
            longitude: self.longitude?,
            timezone: self.timezone.clone(),
        };
        city.is_valid().then_some(city)
    }

    /// A configuration with `city` chosen and the units as they are.
    pub fn with_city(mut self, city: &City) -> Self {
        self.name = city.name.clone();
        self.region = city.region.clone();
        self.country = city.country.clone();
        self.latitude = Some(city.latitude);
        self.longitude = Some(city.longitude);
        self.timezone = city.timezone.clone();
        self
    }

    fn copy_city_from(&mut self, other: &Weather) {
        let units = self.units;
        *self = other.clone();
        self.units = units;
    }
}

/// The keys that make up the city, `[city]`'s.
const CITY_KEYS: [&str; 6] = ["name", "region", "country", "latitude", "longitude", "timezone"];

/// Writes `city` into `file` as the `[city]` table, in one step with what the file already holds
/// kept (comments, order, the units): the keys the city has no value for are taken out, so a
/// region of the city before is not left beside a city without one. A file that is not TOML is
/// not written over.
pub fn save_city(file: &Path, city: &City) -> Result<(), FileError> {
    if !city.is_valid() {
        return Err(FileError {
            file: file.to_owned(),
            line: None,
            reason: gettext("a cidade não tem nome ou coordenadas válidos"),
        });
    }
    let text = |text: &Option<String>| text.as_deref().map(value);
    let values = [
        Some(value(city.name.as_str())),
        text(&city.region),
        text(&city.country),
        Some(value(city.latitude)),
        Some(value(city.longitude)),
        text(&city.timezone),
    ];
    let paths: Vec<[&str; 2]> = CITY_KEYS.iter().map(|key| ["city", key]).collect();
    let changes: Vec<(&[&str], Option<Item>)> = paths
        .iter()
        .zip(values)
        .map(|(path, value)| (path.as_slice(), value))
        .collect();
    crate::set_all(file, &changes)
}

/// A text key's value: a text of some length, not too long, without white space at its ends.
fn text(item: &Item) -> Result<String, String> {
    item.as_str()
        .map(str::trim)
        .filter(|text| is_text(text))
        .map(str::to_owned)
        .ok_or_else(|| gettext("precisa ser um texto entre aspas, que não seja vazio nem longo demais"))
}

/// A coordinate: a number (`-9` is an integer in TOML) within `limit` degrees.
fn degrees(item: &Item, limit: f64) -> Result<f64, String> {
    item.as_float()
        .or_else(|| item.as_integer().map(|n| n as f64))
        .filter(|degrees| degrees.is_finite() && degrees.abs() <= limit)
        .ok_or_else(|| {
            gettext("precisa ser um número de -{limit} a {limit}").replace("{limit}", &limit.to_string())
        })
}

/// A tz database name: letters, digits and the few marks they use, not long.
fn zone(item: &Item) -> Result<String, String> {
    text(item)
        .ok()
        .filter(|zone| is_zone(zone))
        .ok_or_else(|| gettext("precisa ser o nome de um fuso horário, como \"America/Sao_Paulo\""))
}

impl Model for Weather {
    const FILE: &'static str = "weather.toml";
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: &["units"],
            description: "As unidades do clima: \"auto\" (as do idioma e da região do sistema), \"metric\" (°C e km/h) ou \"imperial\" (°F e mph).",
            get: |c| value(c.units.name()),
            set: |c, item| {
                c.units = Units::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"auto\", \"metric\" ou \"imperial\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["city", "name"],
            description: "[city] name: o nome da cidade do Widget de clima. Sem cidade, nada é consultado. O Painel do Widget grava a cidade escolhida; os campos de [city] valem juntos.",
            get: |c| match c.name.is_empty() {
                true => Item::None,
                false => value(c.name.as_str()),
            },
            set: |c, item| {
                c.name = text(item)?;
                Ok(())
            },
        },
        Key {
            path: &["city", "region"],
            description: "[city] region: o estado ou a província da cidade, como a lista de cidades a mostra.",
            get: |c| c.region.as_deref().map_or(Item::None, value),
            set: |c, item| {
                c.region = Some(text(item)?);
                Ok(())
            },
        },
        Key {
            path: &["city", "country"],
            description: "[city] country: o país da cidade.",
            get: |c| c.country.as_deref().map_or(Item::None, value),
            set: |c, item| {
                c.country = Some(text(item)?);
                Ok(())
            },
        },
        Key {
            path: &["city", "latitude"],
            description: "[city] latitude: a latitude da cidade, em graus, de -90 a 90. Só as coordenadas, arredondadas a duas casas (cerca de 1 km), vão ao serviço de previsão.",
            get: |c| c.latitude.map_or(Item::None, value),
            set: |c, item| {
                c.latitude = Some(degrees(item, 90.0)?);
                Ok(())
            },
        },
        Key {
            path: &["city", "longitude"],
            description: "[city] longitude: a longitude da cidade, em graus, de -180 a 180.",
            get: |c| c.longitude.map_or(Item::None, value),
            set: |c, item| {
                c.longitude = Some(degrees(item, 180.0)?);
                Ok(())
            },
        },
        Key {
            path: &["city", "timezone"],
            description: "[city] timezone: o fuso horário da cidade, como \"Europe/Lisbon\".",
            get: |c| c.timezone.as_deref().map_or(Item::None, value),
            set: |c, item| {
                c.timezone = Some(zone(item)?);
                Ok(())
            },
        },
    ];

    /// The city is all or nothing. A key of it that is not valid, or a part missing, leaves the
    /// city that was in force as it was; a file with no `[city]` is no city.
    fn check(
        config: &mut Self,
        in_force: &Self,
        document: &Table,
        line: &dyn Fn(usize) -> usize,
        _warnings: &mut Vec<(Option<usize>, String)>,
    ) -> Vec<Rejected> {
        let Some(city) = document.get("city").and_then(Item::as_table_like) else {
            return Vec::new();
        };
        // the table as it reads on its own, to see whether every key of it did
        let mut read = Weather::default();
        let mut broken = false;
        for key in Self::KEYS.iter().filter(|key| key.path[0] == "city") {
            if let Some(item) = city.get(key.path[1]) {
                broken |= (key.set)(&mut read, item).is_err();
            }
        }
        if broken {
            // `load` reported the key; the city is not half of one and half of another
            config.copy_city_from(in_force);
            return Vec::new();
        }
        let at = document
            .get("city")
            .and_then(Item::span)
            .map(|span| line(span.start));
        let missing =
            |what: &'static [&'static str], reason: String| -> Vec<Rejected> { vec![(what, at, reason)] };
        let reject = |config: &mut Weather, key, reason| {
            config.copy_city_from(in_force);
            missing(key, reason)
        };
        let named = !read.name.is_empty();
        match (named, read.latitude, read.longitude) {
            (true, Some(_), Some(_)) | (false, None, None) => Vec::new(),
            (false, _, _) => reject(config, Self::KEYS[1].path, gettext("falta o nome da cidade")),
            (true, None, _) => reject(config, Self::KEYS[4].path, gettext("falta a latitude da cidade")),
            (true, _, None) => reject(config, Self::KEYS[5].path, gettext("falta a longitude da cidade")),
        }
    }
}
