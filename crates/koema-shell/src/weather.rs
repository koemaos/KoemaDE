//! The weather: the model behind the Widget of the Ilha and its Painel, with no screen. The
//! service is Open-Meteo, which needs no key; a city is chosen by hand, never found by the machine,
//! and nothing is asked of anyone before it is chosen.
//!
//! What leaves the machine, and when:
//!
//! - **A forecast**, to [`FORECAST_HOST`], each 30 minutes while the Widget or the Painel is on
//!   screen: the request line with the chosen city's latitude and longitude rounded to two
//!   decimals (about a kilometre), the variables asked for and `timezone=auto`, the program's
//!   name and version, `Host` and `Connection`. The address of the machine is the service's to
//!   see, as with any request; the service says it keeps its logs for 90 days. The button of the
//!   Painel asks at once, never within a minute of the last request.
//! - **A search**, to [`SEARCH_HOST`], only when the interface asks for it: the text the person
//!   typed, the language of the session (two letters), the number of cities wanted.
//! - No cookie, no identifier, no other header, no compression, no redirect followed, nothing
//!   from the person's account or machine. No location by IP or by anything else. No telemetry.
//! - On disk: the city in `weather.toml` (the person's own file, in `~/.config/koema/`) and the
//!   last answer in `~/.cache/koema/weather.json` (mode 600), which is deleted when the city
//!   changes or is gone.
//!
//! The pieces, from the network up:
//!
//! - [`fetch`]: "GET this address, give the bytes or why not", the one thing asked of the network,
//!   as a trait the tests fill with a server of their own; [`system::soup`] is libsoup 3 on GLib's
//!   main loop, with the system's TLS and proxy, a deadline and a limit on the size.
//! - [`forecast`] and [`city`]: the questions, and what the answers mean (the lenient and the
//!   strict readings of [`forecast::Forecast::parse`]); [`condition`]: the WMO codes as text and
//!   icon; [`units`]: °C and km/h or °F and mph; [`place`]: the rounded coordinates.
//! - [`updater`]: when to ask (30 minutes, one at a time, backoff, 429), a pure policy with the
//!   clock given to it. [`cache`]: the form of the file the last answer is kept in.
//! - [`state`]: what the interface is told ([`state::State`], [`state::Problem`], the texts).
//! - [`system`]: the one that touches the machine, [`system::Service`], which the interface holds.
//!   Its documentation says how the interface uses it.
//! - [`view`]: the Widget of the Ilha as a GTK view, from what [`state::State`] says; the Painel it
//!   opens is the Shell's own (`bar/weather`).
//!
//! The configuration is [`koema_config::weather`].

pub mod cache;
pub mod city;
pub mod condition;
pub mod fetch;
pub mod forecast;
pub mod place;
pub mod state;
pub mod system;
pub mod units;
pub mod updater;
pub mod view;

/// Where the questions go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The forecast, without its query.
    pub forecast: String,
    /// The search for a city, without its query.
    pub search: String,
}

impl Default for Endpoints {
    /// The service itself.
    fn default() -> Self {
        Self {
            forecast: format!("https://{FORECAST_HOST}/v1/forecast"),
            search: format!("https://{SEARCH_HOST}/v1/search"),
        }
    }
}

/// The host the forecast is asked of.
pub const FORECAST_HOST: &str = "api.open-meteo.com";

/// The host the cities are searched on.
pub const SEARCH_HOST: &str = "geocoding-api.open-meteo.com";

/// The name of the service, for the interface to say which one it asks.
pub const SERVICE_NAME: &str = "Open-Meteo";

/// The credit the licence of the data asks for, as its page writes it, to be shown with a link
/// to [`CREDIT_URL`] next to the weather wherever it is shown. Not translated: it is the
/// licence's text.
pub const CREDIT: &str = "Weather data by Open-Meteo.com";

/// Where [`CREDIT`] links to.
pub const CREDIT_URL: &str = "https://open-meteo.com/";

/// The licence of the weather data; it asks for a link to it, [`LICENCE_URL`].
pub const LICENCE: &str = "CC BY 4.0";

/// Where [`LICENCE`] links to.
pub const LICENCE_URL: &str = "https://creativecommons.org/licenses/by/4.0/";

/// The credit the search of cities asks for, as the page of its API writes it, to be shown with a
/// link to [`SEARCH_CREDIT_URL`] where the list of cities is.
pub const SEARCH_CREDIT: &str = "Location data based on GeoNames";

/// Where [`SEARCH_CREDIT`] links to.
pub const SEARCH_CREDIT_URL: &str = "https://www.geonames.org/";

/// The address of a server of the test's own, as a test gives it to the Shell: only one on this
/// machine (`http://127.0.0.1:<port>`) is taken, so that the variable that carries it can never
/// send a question anywhere else.
pub fn local_server(address: &str) -> Option<&str> {
    // only digits after the colon: a path or an `@` there would name another host
    let port = address.strip_prefix("http://127.0.0.1:")?;
    (!port.is_empty() && port.bytes().all(|digit| digit.is_ascii_digit())).then_some(address)
}
