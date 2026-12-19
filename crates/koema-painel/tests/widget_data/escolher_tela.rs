//! The list xdg-desktop-portal-wlr gives the screen chooser.

use koema_painel::escolher_tela::{Choice, Kind, parse};

fn monitor(line: &str, title: &str, detail: &str) -> Choice {
    Choice {
        kind: Kind::Monitor,
        line: line.into(),
        title: title.into(),
        detail: detail.into(),
    }
}

fn window(line: &str, title: &str, detail: &str) -> Choice {
    Choice {
        kind: Kind::Window,
        line: line.into(),
        title: title.into(),
        detail: detail.into(),
    }
}

#[test]
fn monitors_and_windows_are_listed_each_keeps_its_line_to_be_given_back_and_noise_is_left_out() {
    let input = "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\nWindow: Terminal (foot)\nMonitor: HDMI-A-1\nMonitor: \nlixo\nWindow: \n";
    assert_eq!(
        parse(input),
        [
            monitor("Monitor: DP-1 Dell Inc. U2720Q (DP-1)", "DP-1", "Dell Inc. U2720Q (DP-1)"),
            window("Window: Terminal (foot)", "Terminal", "foot"),
            monitor("Monitor: HDMI-A-1", "HDMI-A-1", ""),
        ]
    );
    assert!(parse("").is_empty());
}

#[test]
fn a_window_line_is_read_whichever_field_the_portal_puts_the_identifier_in() {
    let id = "AbCdEfGh1234567890AbCdEfGh123456";
    assert_eq!(id.len(), 32);
    // identifier first, then the title
    assert_eq!(
        parse(&format!("Window: {id} (Notas de hoje)\n")),
        [window(&format!("Window: {id} (Notas de hoje)"), "Notas de hoje", "")]
    );
    // the title first, then the identifier
    assert_eq!(
        parse(&format!("Window: Notas (de hoje) ({id})\n")),
        [window(&format!("Window: Notas (de hoje) ({id})"), "Notas (de hoje)", "")]
    );
    // a title with parentheses and an application
    assert_eq!(
        parse("Window: Caixa (1) - Correio (mail)\n"),
        [window("Window: Caixa (1) - Correio (mail)", "Caixa (1) - Correio", "mail")]
    );
    // no parentheses at all: the whole text is the title
    assert_eq!(
        parse("Window: so um texto\n"),
        [window("Window: so um texto", "so um texto", "")]
    );
}

#[test]
fn a_window_named_by_its_title_alone_gets_the_application_when_only_one_has_that_title() {
    let id = "AbCdEfGh1234567890AbCdEfGh123456";
    let mut choices = parse(&format!("Window: Notas ({id})\nWindow: Terminal ({id})\nWindow: Outra ({id})\nWindow: Com (foot)\n"));
    let windows = serde_json::json!([
        {"title": "Notas", "app_id": "editor"},
        {"title": "Terminal", "app_id": "foot"},
        {"title": "Terminal", "app_id": "kitty"},
        {"title": "Com", "app_id": "outro"},
    ]);
    koema_painel::escolher_tela::fill_applications(&mut choices, &windows);
    let details: Vec<&str> = choices.iter().map(|c| c.detail.as_str()).collect();
    // two windows with one title: not guessed; one the portal gave the application of: kept
    assert_eq!(details, ["editor", "", "", "foot"]);
}
