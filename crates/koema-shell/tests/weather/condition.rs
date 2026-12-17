//! The WMO weather codes as text and icon.

use std::collections::HashSet;

use koema_shell::weather::condition::Condition;

/// (code, the Portuguese text, the icon by day, the icon by night)
const TABLE: [(u16, &str, &str, &str); 28] = [
    (
        0,
        "Céu limpo",
        "weather-clear-symbolic",
        "weather-clear-night-symbolic",
    ),
    (
        1,
        "Predominantemente limpo",
        "weather-few-clouds-symbolic",
        "weather-few-clouds-night-symbolic",
    ),
    (
        2,
        "Parcialmente nublado",
        "weather-few-clouds-symbolic",
        "weather-few-clouds-night-symbolic",
    ),
    (
        3,
        "Nublado",
        "weather-overcast-symbolic",
        "weather-overcast-symbolic",
    ),
    (45, "Nevoeiro", "weather-fog-symbolic", "weather-fog-symbolic"),
    (
        48,
        "Nevoeiro com geada",
        "weather-fog-symbolic",
        "weather-fog-symbolic",
    ),
    (
        51,
        "Garoa fraca",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        53,
        "Garoa",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        55,
        "Garoa forte",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        56,
        "Garoa congelante fraca",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        57,
        "Garoa congelante forte",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        61,
        "Chuva fraca",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        63,
        "Chuva",
        "weather-showers-symbolic",
        "weather-showers-symbolic",
    ),
    (
        65,
        "Chuva forte",
        "weather-showers-symbolic",
        "weather-showers-symbolic",
    ),
    (
        66,
        "Chuva congelante fraca",
        "weather-showers-symbolic",
        "weather-showers-symbolic",
    ),
    (
        67,
        "Chuva congelante forte",
        "weather-showers-symbolic",
        "weather-showers-symbolic",
    ),
    (71, "Neve fraca", "weather-snow-symbolic", "weather-snow-symbolic"),
    (73, "Neve", "weather-snow-symbolic", "weather-snow-symbolic"),
    (75, "Neve forte", "weather-snow-symbolic", "weather-snow-symbolic"),
    (
        77,
        "Grãos de neve",
        "weather-snow-symbolic",
        "weather-snow-symbolic",
    ),
    (
        80,
        "Pancadas de chuva fracas",
        "weather-showers-scattered-symbolic",
        "weather-showers-scattered-symbolic",
    ),
    (
        81,
        "Pancadas de chuva",
        "weather-showers-symbolic",
        "weather-showers-symbolic",
    ),
    (
        82,
        "Pancadas de chuva fortes",
        "weather-showers-symbolic",
        "weather-showers-symbolic",
    ),
    (
        85,
        "Pancadas de neve fracas",
        "weather-snow-symbolic",
        "weather-snow-symbolic",
    ),
    (
        86,
        "Pancadas de neve fortes",
        "weather-snow-symbolic",
        "weather-snow-symbolic",
    ),
    (95, "Trovoada", "weather-storm-symbolic", "weather-storm-symbolic"),
    (
        96,
        "Trovoada com granizo",
        "weather-storm-symbolic",
        "weather-storm-symbolic",
    ),
    (
        99,
        "Trovoada com granizo forte",
        "weather-storm-symbolic",
        "weather-storm-symbolic",
    ),
];

#[test]
fn every_code_of_the_wmo_table_has_its_text_and_icons() {
    for (code, text, day, night) in TABLE {
        let condition = Condition::from_code(Some(code));
        assert_ne!(condition, Condition::Unknown, "code {code}");
        assert_eq!(condition.text(), text, "code {code}");
        assert_eq!(condition.icon(false), day, "code {code}");
        assert_eq!(condition.icon(true), night, "code {code}");
    }
}

#[test]
fn the_table_of_the_code_covers_the_same_codes_once_each() {
    let known: Vec<u16> = Condition::KNOWN.iter().map(|(code, _)| *code).collect();
    let tested: Vec<u16> = TABLE.iter().map(|row| row.0).collect();
    assert_eq!(known, tested);
    let distinct: HashSet<_> = Condition::KNOWN.iter().map(|(_, condition)| *condition).collect();
    assert_eq!(distinct.len(), 28);
    // two codes that read the same would leave one of them unheard
    let texts: HashSet<_> = TABLE.iter().map(|row| row.1).collect();
    assert_eq!(texts.len(), 28);
}

#[test]
fn a_code_that_is_not_known_is_neutral_and_never_a_panic() {
    for code in [
        None,
        Some(4),
        Some(10),
        Some(44),
        Some(49),
        Some(100),
        Some(255),
        Some(1000),
        Some(u16::MAX),
    ] {
        let condition = Condition::from_code(code);
        assert_eq!(condition, Condition::Unknown, "{code:?}");
        assert_eq!(condition.text(), "Condição desconhecida");
        assert_eq!(condition.icon(false), "dialog-question-symbolic");
        assert_eq!(condition.icon(true), "dialog-question-symbolic");
    }
}

/// The icons the Adwaita theme of this machine has, when it has the theme.
fn adwaita_has(icon: &str) -> Option<bool> {
    let mut themes = glib::system_data_dirs()
        .into_iter()
        .map(|dir| dir.join("icons/Adwaita"))
        .filter(|theme| theme.is_dir())
        .peekable();
    themes.peek()?;
    Some(themes.any(|theme| {
        ["symbolic/status", "symbolic/legacy"]
            .iter()
            .any(|folder| theme.join(folder).join(format!("{icon}.svg")).exists())
    }))
}

#[test]
fn every_icon_is_one_the_adwaita_theme_has() {
    let icons: HashSet<&str> = TABLE
        .iter()
        .flat_map(|row| [row.2, row.3])
        .chain(["dialog-question-symbolic", "weather-severe-alert-symbolic"])
        .collect();
    for icon in icons {
        match adwaita_has(icon) {
            Some(has) => assert!(has, "{icon} is not in the Adwaita theme"),
            None => {
                eprintln!("the Adwaita icon theme is not installed here: the icons are not checked");
                return;
            }
        }
    }
}
