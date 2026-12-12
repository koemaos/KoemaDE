//! The list xdg-desktop-portal-wlr gives the screen chooser.

use koema_painel::escolher_tela::{Monitor, parse};

#[test]
fn only_whole_monitors_are_listed_and_each_keeps_its_line_to_be_given_back() {
    let input =
        "Monitor: DP-1 Dell Inc. U2720Q (DP-1)\nWindow: Terminal (abc)\nMonitor: HDMI-A-1\nMonitor: \nlixo\n";
    assert_eq!(
        parse(input),
        [
            Monitor {
                line: "Monitor: DP-1 Dell Inc. U2720Q (DP-1)".into(),
                name: "DP-1".into(),
                description: "Dell Inc. U2720Q (DP-1)".into(),
            },
            Monitor {
                line: "Monitor: HDMI-A-1".into(),
                name: "HDMI-A-1".into(),
                description: String::new(),
            },
        ]
    );
    assert!(parse("").is_empty());
}
