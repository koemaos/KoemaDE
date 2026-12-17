//! The weather: what is asked of the service, what its answers mean, when it is asked again and
//! what the interface is told. The tests never reach the internet: the service is a server of the
//! test's own on 127.0.0.1 (`server`), the answers are recordings of the real one (`fixtures`),
//! and the time is the test's. No translation is installed, so the texts are the pt-BR ones.

mod cache;
mod city;
mod condition;
mod forecast;
mod server;
mod service;
mod soup;
mod state;
mod units;
mod updater;
mod view;

use std::path::Path;

/// A recorded answer of the service, in `tests/weather/fixtures`.
pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/weather/fixtures")
            .join(name),
    )
    .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The instant of a UTC reading, from GLib: an oracle that is not the code under test.
pub fn utc(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> i64 {
    glib::DateTime::from_utc(year, month, day, hour, minute, f64::from(second))
        .expect("a real instant")
        .to_unix()
}
