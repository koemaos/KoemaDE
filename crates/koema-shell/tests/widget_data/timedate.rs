//! "Dados dos widgets": the zone search, the time typed by hand and the words of the Data e hora
//! page, fed what `timedated` would say.

use koema_shell::timedate::{MAX_ERROR, MAX_ZONES, find_zones, parse_moment, refusal_text, zone_text};

fn zones(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_zone_search_ignores_case_underscores_and_the_order_of_the_words() {
    let all = zones(&[
        "America/Sao_Paulo",
        "America/New_York",
        "Asia/Tokyo",
        "Europe/Lisbon",
    ]);
    assert_eq!(find_zones(&all, "sao paulo"), ["America/Sao_Paulo"]);
    assert_eq!(find_zones(&all, "SAO_PAULO"), ["America/Sao_Paulo"]);
    assert_eq!(find_zones(&all, "paulo america"), ["America/Sao_Paulo"]);
    assert_eq!(
        find_zones(&all, "america"),
        ["America/Sao_Paulo", "America/New_York"]
    );
    assert!(find_zones(&all, "atlantis").is_empty());
}

#[test]
fn a_search_with_nothing_in_it_finds_nothing_and_a_long_one_is_cut() {
    let all: Vec<String> = (0..500).map(|n| format!("Area/City{n}")).collect();
    assert!(find_zones(&all, "").is_empty());
    assert!(find_zones(&all, "   ").is_empty());
    assert_eq!(find_zones(&all, "city").len(), MAX_ZONES);
}

#[test]
fn a_zone_is_shown_with_spaces() {
    assert_eq!(zone_text("America/Sao_Paulo"), "America/Sao Paulo");
}

#[test]
fn the_time_typed_is_read_as_the_wall_clock_of_the_zone() {
    // 2026-12-31 14:30 UTC
    let utc = 1_798_727_400 * 1_000_000;
    assert_eq!(parse_moment("2026-12-31", "14:30", "UTC"), Some(utc));
    assert_eq!(parse_moment(" 31/12/2026 ", " 14:30:00 ", "UTC"), Some(utc));
    assert_eq!(
        parse_moment("2026-12-31", "14:30:15", "UTC"),
        Some(utc + 15_000_000)
    );
    // the same wall clock three hours behind UTC is three hours later
    assert_eq!(parse_moment("2026-12-31", "11:30", "-03:00"), Some(utc));
}

#[test]
fn a_date_or_time_that_is_none_is_refused() {
    for (date, time) in [
        ("", "14:30"),
        ("2026-12-31", ""),
        ("2026-13-01", "14:30"),
        ("2026-02-30", "14:30"),
        ("2026-12-31", "25:00"),
        ("2026-12-31", "14:60"),
        ("2026-12-31", "14:30:61"),
        ("2026-12-31", "14:30:00:00"),
        ("2026-12", "14:30"),
        ("amanhã", "agora"),
        ("2026-12-31", "-1:30"),
        ("1969-12-31", "23:59"),
        ("20261-12-31", "14:30"),
    ] {
        assert_eq!(parse_moment(date, time, "UTC"), None, "{date} {time}");
    }
}

#[test]
fn a_refusal_is_a_plain_sentence_and_what_the_service_says_is_cut() {
    assert_eq!(
        refusal_text("org.freedesktop.DBus.Error.AccessDenied", "whatever"),
        "Não foi possível mudar a data e a hora: o sistema não autorizou."
    );
    let said = refusal_text(
        "org.freedesktop.DBus.Error.Failed",
        &format!("a\nb{}", "x".repeat(500)),
    );
    assert!(
        said.starts_with("Não foi possível mudar a data e a hora. a b"),
        "{said}"
    );
    assert!(!said.contains('\n'));
    assert!(
        said.chars().count() < MAX_ERROR + 60,
        "cut: {}",
        said.chars().count()
    );
}
