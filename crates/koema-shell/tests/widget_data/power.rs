//! "Dados dos widgets": the battery and the power plan, fed what UPower and
//! power-profiles-daemon would say.

use koema_shell::power::{
    Battery, Charge, PROFILES, Profile, absent_text, battery_text, degraded_note, degraded_text,
    duration_text, refusal_text,
};

fn battery(percentage: u32, charge: Charge, time_to_empty: u64, time_to_full: u64) -> Battery {
    Battery {
        percentage,
        charge,
        time_to_empty,
        time_to_full,
    }
}

#[test]
fn a_duration_is_hours_and_minutes_rounded_up() {
    assert_eq!(duration_text(4800), "1 h 20 min");
    assert_eq!(duration_text(7200), "2 h");
    assert_eq!(duration_text(2700), "45 min");
    assert_eq!(duration_text(61), "2 min");
    assert_eq!(duration_text(1), "1 min");
}

#[test]
fn the_battery_line_says_percent_state_and_time() {
    let line = |battery| battery_text(&battery);
    assert_eq!(
        line(battery(73, Charge::Charging, 0, 4800)),
        "73% · carregando · 1 h 20 min para encher"
    );
    assert_eq!(
        line(battery(40, Charge::Discharging, 11_100, 0)),
        "40% · descarregando · 3 h 5 min restantes"
    );
    // no estimate yet: no time
    assert_eq!(line(battery(73, Charge::Charging, 0, 0)), "73% · carregando");
    assert_eq!(
        line(battery(73, Charge::Discharging, 0, 0)),
        "73% · descarregando"
    );
    assert_eq!(line(battery(100, Charge::Full, 0, 0)), "Bateria cheia");
    assert_eq!(line(battery(0, Charge::Empty, 0, 0)), "0% · vazia");
    assert_eq!(
        line(battery(80, Charge::PendingCharge, 0, 0)),
        "80% · na tomada, sem carregar"
    );
    assert_eq!(
        line(battery(80, Charge::PendingDischarge, 0, 0)),
        "80% · na bateria"
    );
    assert_eq!(line(battery(55, Charge::Unknown, 0, 0)), "55%");
}

#[test]
fn upowers_states_are_read_by_number() {
    let states: Vec<Charge> = (0..8).map(Charge::from_upower).collect();
    assert_eq!(
        states,
        [
            Charge::Unknown,
            Charge::Charging,
            Charge::Discharging,
            Charge::Empty,
            Charge::Full,
            Charge::PendingCharge,
            Charge::PendingDischarge,
            Charge::Unknown,
        ]
    );
}

#[test]
fn the_plans_are_named_and_ordered_economia_equilibrado_desempenho() {
    let names: Vec<String> = PROFILES.iter().map(|profile| profile.name()).collect();
    assert_eq!(names, ["Economia", "Equilibrado", "Desempenho"]);
    for profile in PROFILES {
        assert_eq!(Profile::from_id(profile.id()), Some(profile));
    }
    assert_eq!(Profile::from_id("turbo"), None);
}

#[test]
fn a_reduced_performance_is_said_in_words_and_what_is_unknown_is_cut_text() {
    assert_eq!(
        degraded_note("high-operating-temperature"),
        "Desempenho reduzido: a temperatura está alta."
    );
    assert_eq!(
        degraded_text("lap-detected,high-operating-temperature"),
        "o computador está no colo, a temperatura está alta"
    );
    let long = "x".repeat(500);
    assert_eq!(
        degraded_text(&long).chars().count(),
        koema_shell::power::MAX_ERROR + 1
    );
    assert_eq!(degraded_text("a\nb"), "a b");
}

#[test]
fn a_refusal_and_an_absent_daemon_have_their_own_words() {
    assert_eq!(
        refusal_text("", "Unable to set it"),
        "Não foi possível mudar o plano de energia. Unable to set it"
    );
    // a "no" is said in our words, not the service's
    assert_eq!(
        refusal_text(
            "org.freedesktop.DBus.Error.AccessDenied",
            "Not Authorized: net.hadess.x"
        ),
        "Não foi possível mudar o plano de energia: o sistema não autorizou."
    );
    assert!(refusal_text("", &"y".repeat(500)).chars().count() < 300);
    assert!(absent_text().contains("não está instalado ou não está rodando"));
}
