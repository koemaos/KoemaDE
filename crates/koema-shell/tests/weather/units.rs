//! The units: what the system and the file say, and how a number is written.

use koema_config::weather::Units;
use koema_shell::weather::units::{
    System, degrees, language_code, measurement_locale, of_locale, percent_text, resolve, speed_text,
    temperature_text, temperature_unit,
};

#[test]
fn the_units_come_from_the_locale_of_measure_as_the_c_library_picks_it() {
    let pick = |all, measurement, lang| measurement_locale(all, measurement, lang);
    assert_eq!(
        pick(None, None, Some("en_US.UTF-8")).as_deref(),
        Some("en_US.UTF-8")
    );
    // LC_MEASUREMENT beats LANG, and LC_ALL beats both
    assert_eq!(
        pick(None, Some("en_US.UTF-8"), Some("pt_BR.UTF-8")).as_deref(),
        Some("en_US.UTF-8")
    );
    assert_eq!(
        pick(Some("pt_BR.UTF-8"), Some("en_US.UTF-8"), Some("en_US.UTF-8")).as_deref(),
        Some("pt_BR.UTF-8")
    );
    // an empty one is unset
    assert_eq!(
        pick(Some(""), Some(""), Some("pt_BR.UTF-8")).as_deref(),
        Some("pt_BR.UTF-8")
    );
    assert_eq!(pick(None, None, None), None);
    assert_eq!(pick(Some(""), None, Some("")), None);
    // an English reader in Brazil keeps the units of Brazil: the list of languages is no input
    let brazil = pick(None, None, Some("pt_BR.UTF-8"));
    assert_eq!(resolve(Units::Auto, brazil.as_deref()), System::Metric);
    let american = pick(None, None, Some("en_US.UTF-8"));
    assert_eq!(resolve(Units::Auto, american.as_deref()), System::Imperial);
    // the C locale has no region
    assert_eq!(
        resolve(Units::Auto, pick(None, None, Some("C")).as_deref()),
        System::Metric
    );
}

#[test]
fn the_locale_says_the_system() {
    for (locale, system) in [
        ("en_US.UTF-8", System::Imperial),
        ("en_US", System::Imperial),
        ("en_US@euro", System::Imperial),
        ("es_US.UTF-8", System::Imperial),
        ("en_PR", System::Imperial),
        ("en_BS.UTF-8", System::Imperial),
        ("pt_BR.UTF-8", System::Metric),
        ("pt_PT", System::Metric),
        ("es_MX.UTF-8", System::Metric),
        ("es_ES", System::Metric),
        ("en_GB.UTF-8", System::Metric),
        ("en_CA", System::Metric),
        ("en_AU", System::Metric),
        // no region: the language alone does not say
        ("en", System::Metric),
        ("en.UTF-8", System::Metric),
        ("C", System::Metric),
        ("C.UTF-8", System::Metric),
        ("", System::Metric),
        // lower case is not a region
        ("en_us", System::Metric),
    ] {
        assert_eq!(of_locale(locale), system, "{locale:?}");
    }
}

#[test]
fn the_file_beats_the_locale_and_auto_follows_it() {
    assert_eq!(resolve(Units::Metric, Some("en_US.UTF-8")), System::Metric);
    assert_eq!(resolve(Units::Imperial, Some("pt_BR.UTF-8")), System::Imperial);
    assert_eq!(resolve(Units::Imperial, None), System::Imperial);
    assert_eq!(resolve(Units::Auto, Some("en_US.UTF-8")), System::Imperial);
    assert_eq!(resolve(Units::Auto, Some("pt_BR.UTF-8")), System::Metric);
    assert_eq!(resolve(Units::Auto, None), System::Metric);
}

#[test]
fn the_language_sent_to_the_search_is_two_or_three_lower_case_letters() {
    for (locale, code) in [
        (Some("pt_BR.UTF-8"), "pt"),
        (Some("en_US"), "en"),
        (Some("es_MX.UTF-8"), "es"),
        (Some("es-419"), "es"),
        (Some("zh_CN.UTF-8"), "zh"),
        (Some("fil_PH"), "fil"),
        (Some("PT_br"), "pt"),
        // nothing a language can be
        (None, "en"),
        (Some("C"), "en"),
        (Some("C.UTF-8"), "en"),
        (Some("POSIX"), "en"),
        (Some(""), "en"),
        (Some("a1_BR"), "en"),
        (Some("é_BR"), "en"),
    ] {
        assert_eq!(language_code(locale), code, "{locale:?}");
    }
}

#[test]
fn a_temperature_is_rounded_in_the_degrees_of_the_system() {
    // (°C, metric, imperial)
    for (celsius, metric, imperial) in [
        (0.0, 0, 32),
        (22.5, 23, 73),
        (22.4, 22, 72),
        (37.0, 37, 99),
        (-40.0, -40, -40),
        (100.0, 100, 212),
        (-17.8, -18, 0),
        (-0.4, 0, 31),
        (-0.5, -1, 31),
    ] {
        assert_eq!(degrees(celsius, System::Metric), metric, "{celsius} °C");
        assert_eq!(degrees(celsius, System::Imperial), imperial, "{celsius} °C");
    }
}

#[test]
fn a_small_negative_is_never_written_minus_zero() {
    assert_eq!(temperature_text(-0.4, System::Metric), "0°");
    assert_eq!(temperature_text(-0.0, System::Metric), "0°");
    assert_eq!(temperature_text(-0.6, System::Metric), "-1°");
}

#[test]
fn the_widgets_degrees_have_no_letter_and_the_unit_is_apart() {
    assert_eq!(temperature_text(23.0, System::Metric), "23°");
    assert_eq!(temperature_text(23.0, System::Imperial), "73°");
    assert_eq!(temperature_unit(System::Metric), "°C");
    assert_eq!(temperature_unit(System::Imperial), "°F");
}

#[test]
fn a_speed_is_in_kilometres_or_miles_an_hour() {
    assert_eq!(speed_text(12.4, System::Metric), "12 km/h");
    assert_eq!(speed_text(0.0, System::Metric), "0 km/h");
    assert_eq!(speed_text(12.4, System::Imperial), "8 mph");
    assert_eq!(speed_text(100.0, System::Imperial), "62 mph");
    assert_eq!(percent_text(65), "65%");
}
