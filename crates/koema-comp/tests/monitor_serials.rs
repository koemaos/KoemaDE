//! "Koema Comp sem tela": each monitor's serial number reaches the Koema Shell through
//! `koema_shell_v1` version 4, for every `wl_output` it binds, so it can tell the monitors apart
//! as `koema-comp.toml` does; a shell of version 3 is told none.

mod common;

use common::*;

fn serials(shell: &TestClient, outputs: &[wayland_client::protocol::wl_output::WlOutput]) -> Vec<String> {
    let told = &shell.events.output_serials;
    assert_eq!(told.len(), outputs.len(), "each told once: {told:?}");
    let serial = |output| told.iter().find(|(o, _)| o == output).map(|(_, s)| s.clone());
    outputs.iter().map(|o| serial(o).expect("told")).collect()
}

#[test]
fn the_shell_is_told_each_monitors_serial_and_empty_for_one_that_gives_none() {
    let mut koema_comp = Headless::new();
    koema_comp.add_monitor("", OUTPUT_SIZE);
    // what the real session writes for a field the EDID lacks
    koema_comp.add_monitor("Unknown", OUTPUT_SIZE);
    let (mut shell, _) = koema_comp.connect_shell_at(4);
    let outputs: Vec<_> = (0..3).map(|i| shell.bind_output(i)).collect();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(serials(&shell, &outputs), ["0", "", ""]);
}

#[test]
fn a_monitor_bound_before_the_shell_or_plugged_in_after_is_told_too() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let first = shell.bind_output(0);
    koema_comp.roundtrip(&mut shell);
    let _: koema_protocol::client::koema_shell_v1::KoemaShellV1 = shell.bind(4);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(serials(&shell, std::slice::from_ref(&first)), ["0"]);

    koema_comp.add_monitor("TESTSERIAL01", OUTPUT_SIZE);
    koema_comp.roundtrip(&mut shell);
    let second = shell.bind_output(1);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(serials(&shell, &[first, second]), ["0", "TESTSERIAL01"]);
}

#[test]
fn a_shell_of_version_3_is_told_no_serial() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_at(3);
    shell.bind_output(0);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.output_serials.is_empty());
}
