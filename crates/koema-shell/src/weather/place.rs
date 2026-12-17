//! Where the forecast is asked for: the coordinates of the chosen city, rounded to hundredths of
//! a degree (about a kilometre). It is the only thing about the person's place that ever leaves
//! the machine, and it is made here, so no longer number can go out whatever the file says.

use koema_config::weather::City;
use serde::{Deserialize, Serialize};

/// A latitude and a longitude in hundredths of a degree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    latitude: i32,
    longitude: i32,
}

/// A coordinate in hundredths as the service's address writes it: `-23.55`, `0.00`, `139.69`.
fn hundredths(value: i32) -> String {
    let sign = if value < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", value.abs() / 100, value.abs() % 100)
}

impl Place {
    /// The place of `latitude` and `longitude` in degrees; none for a number that is not a place
    /// on the globe (not finite, or beyond 90 and 180).
    pub fn new(latitude: f64, longitude: f64) -> Option<Place> {
        let real = |value: f64, limit: f64| value.is_finite() && value.abs() <= limit;
        (real(latitude, 90.0) && real(longitude, 180.0)).then(|| Place {
            latitude: (latitude * 100.0).round() as i32,
            longitude: (longitude * 100.0).round() as i32,
        })
    }

    /// The place of a city.
    pub fn of(city: &City) -> Option<Place> {
        Place::new(city.latitude, city.longitude)
    }

    /// For the address: "-23.55".
    pub fn latitude_text(self) -> String {
        hundredths(self.latitude)
    }

    /// For the address: "-46.63".
    pub fn longitude_text(self) -> String {
        hundredths(self.longitude)
    }

    /// Whether the place is inside the globe: what a cache file that was edited is checked with.
    pub fn is_valid(self) -> bool {
        self.latitude.abs() <= 9000 && self.longitude.abs() <= 18000
    }
}
