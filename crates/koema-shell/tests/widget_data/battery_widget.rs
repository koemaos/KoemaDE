//! "Dados dos widgets": what the Ilha's battery Widget and its Painel say for each state UPower
//! can be in. No window and no D-Bus: only the model.

use koema_shell::power::{
    Battery, Charge,
    widget::{CRITICAL, LOW, Level, level, panel, sample, shown},
};

fn battery(percentage: u32, charge: Charge, time_to_empty: u64, time_to_full: u64) -> Battery {
    Battery {
        percentage,
        charge,
        time_to_empty,
        time_to_full,
    }
}

const ALL: [Charge; 7] = [
    Charge::Charging,
    Charge::Discharging,
    Charge::Empty,
    Charge::Full,
    Charge::PendingCharge,
    Charge::PendingDischarge,
    Charge::Unknown,
];

#[test]
fn the_levels_of_a_battery_on_its_own_are_normal_low_and_critical() {
    for charge in [Charge::Discharging, Charge::PendingDischarge] {
        let at = |percentage| level(&battery(percentage, charge, 0, 0));
        assert_eq!(at(100), Level::Normal);
        assert_eq!(at(LOW + 1), Level::Normal);
        assert_eq!(at(LOW), Level::Low);
        assert_eq!(at(CRITICAL + 1), Level::Low);
        assert_eq!(at(CRITICAL), Level::Critical);
        assert_eq!(at(0), Level::Critical);
    }
    // empty is critical whatever the number says
    assert_eq!(level(&battery(7, Charge::Empty, 0, 0)), Level::Critical);
    assert_eq!(level(&battery(90, Charge::Empty, 0, 0)), Level::Critical);
}

#[test]
fn a_battery_that_charges_or_is_full_is_never_a_warning() {
    for percentage in [0, 3, 10, 20, 50] {
        assert_eq!(
            level(&battery(percentage, Charge::Charging, 0, 0)),
            Level::Charging
        );
        assert_eq!(
            level(&battery(percentage, Charge::PendingCharge, 0, 0)),
            Level::Charging
        );
        // not known to be on its own: never alarmed
        assert_eq!(level(&battery(percentage, Charge::Unknown, 0, 0)), Level::Normal);
    }
    assert_eq!(level(&battery(100, Charge::Full, 0, 0)), Level::Full);
    // full by the battery's own threshold, and not at 100
    assert_eq!(level(&battery(80, Charge::Full, 0, 0)), Level::Full);
}

#[test]
fn the_widget_shows_the_charge_in_percent_and_the_bolt_only_while_it_comes_in() {
    let at = |charge| shown(&battery(73, charge, 0, 0));
    for charge in ALL {
        let shown = at(charge);
        assert_eq!(shown.text, "73%", "{charge:?}");
        assert!((shown.fraction - 0.73).abs() < 1e-9);
        assert_eq!(
            shown.bolt,
            matches!(charge, Charge::Charging | Charge::PendingCharge),
            "{charge:?}"
        );
    }
    assert_eq!(shown(&battery(0, Charge::Discharging, 0, 0)).fraction, 0.0);
    assert_eq!(shown(&battery(100, Charge::Full, 0, 0)).fraction, 1.0);
}

#[test]
fn the_tip_says_the_line_of_the_energia_page_and_names_the_warning() {
    assert_eq!(
        shown(&battery(73, Charge::Charging, 0, 4800)).tooltip,
        "73% · carregando · 1 h 20 min para encher"
    );
    assert_eq!(
        shown(&battery(60, Charge::Discharging, 9000, 0)).tooltip,
        "60% · descarregando · 2 h 30 min restantes"
    );
    assert_eq!(
        shown(&battery(18, Charge::Discharging, 2700, 0)).tooltip,
        "18% · descarregando · 45 min restantes. Bateria baixa."
    );
    assert_eq!(
        shown(&battery(6, Charge::Discharging, 600, 0)).tooltip,
        "6% · descarregando · 10 min restantes. Bateria crítica."
    );
    assert_eq!(
        shown(&battery(0, Charge::Empty, 0, 0)).tooltip,
        "0% · vazia. Bateria crítica."
    );
    assert_eq!(shown(&battery(100, Charge::Full, 0, 0)).tooltip, "Bateria cheia");
    // charging at 5% is not a warning
    assert_eq!(
        shown(&battery(5, Charge::Charging, 0, 3600)).tooltip,
        "5% · carregando · 1 h para encher"
    );
}

#[test]
fn the_painel_says_the_state_and_the_time_apart() {
    let said = panel(&battery(73, Charge::Charging, 0, 4800));
    assert_eq!(said.percent, "73%");
    assert_eq!(said.state, "carregando");
    assert_eq!(said.time.as_deref(), Some("1 h 20 min para encher"));
    assert_eq!(said.level, Level::Charging);
    let said = panel(&battery(40, Charge::Discharging, 11_100, 0));
    assert_eq!(said.state, "descarregando");
    assert_eq!(said.time.as_deref(), Some("3 h 5 min restantes"));
    // a time UPower does not know is no line at all
    assert_eq!(panel(&battery(40, Charge::Discharging, 0, 0)).time, None);
    // the time that is not the one of the state does not show
    assert_eq!(panel(&battery(40, Charge::Discharging, 0, 900)).time, None);
    assert_eq!(panel(&battery(40, Charge::Charging, 900, 0)).time, None);
    let full = panel(&battery(100, Charge::Full, 0, 0));
    assert_eq!(full.state, "cheia");
    assert_eq!(full.time, None);
    assert_eq!(
        panel(&battery(80, Charge::PendingCharge, 0, 0)).state,
        "na tomada"
    );
    assert_eq!(
        panel(&battery(80, Charge::PendingDischarge, 0, 0)).state,
        "na bateria"
    );
    assert_eq!(panel(&battery(0, Charge::Empty, 0, 0)).state, "vazia");
    assert_eq!(panel(&battery(55, Charge::Unknown, 0, 0)).state, "");
}

#[test]
fn the_painel_names_a_low_or_critical_battery_in_words_too() {
    let warning = |percentage, charge| panel(&battery(percentage, charge, 600, 600)).warning;
    assert_eq!(
        warning(18, Charge::Discharging).as_deref(),
        Some("Bateria baixa.")
    );
    assert_eq!(
        warning(6, Charge::Discharging).as_deref(),
        Some("Bateria crítica.")
    );
    assert_eq!(warning(0, Charge::Empty).as_deref(), Some("Bateria crítica."));
    for (percentage, charge) in [
        (60, Charge::Discharging),
        (5, Charge::Charging),
        (100, Charge::Full),
    ] {
        assert_eq!(warning(percentage, charge), None, "{percentage} {charge:?}");
    }
}

#[test]
fn the_sample_of_the_painel_de_configuracoes_is_a_charging_battery() {
    let sample = sample();
    assert_eq!(sample.text, "73%");
    assert!(sample.bolt);
}
