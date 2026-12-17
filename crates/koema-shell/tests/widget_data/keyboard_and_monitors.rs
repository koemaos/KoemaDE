//! What Koema Comp tells of the keyboard and the monitors, kept for the keyboard layout widget and
//! for the bars' `monitors`: monitors are plain numbers here.

use koema_config::koema_comp::MonitorId;
use koema_shell::keyboard_and_monitors::{KeyboardLayout, Told};

fn layout(layout: &str, variant: &str, name: &str) -> KeyboardLayout {
    KeyboardLayout {
        layout: layout.into(),
        variant: variant.into(),
        name: name.into(),
    }
}

fn tell_layouts(told: &mut Told<u32>, layouts: &[KeyboardLayout], active: u32) {
    for l in layouts {
        told.keyboard_layout(l.clone());
    }
    told.keyboard_layouts_done();
    told.active_keyboard_layout(active);
}

#[test]
fn the_layouts_are_kept_whole_with_the_one_in_force_and_a_change_is_reported_once() {
    let mut told = Told::<u32>::default();
    assert_eq!((told.layouts(), told.active_layout()), (&[][..], None));
    assert!(!told.take_changed());

    let br_us = [
        layout("br", "abnt2", "Portuguese (Brazil)"),
        layout("us", "", "English (US)"),
    ];
    told.keyboard_layout(br_us[0].clone());
    assert!(told.layouts().is_empty(), "not whole yet");
    told.keyboard_layout(br_us[1].clone());
    told.keyboard_layouts_done();
    told.active_keyboard_layout(0);
    assert_eq!((told.layouts(), told.active_layout()), (&br_us[..], Some(0)));
    assert!(told.take_changed());
    assert!(!told.take_changed(), "reported once");

    told.active_keyboard_layout(1);
    assert_eq!(told.active_layout(), Some(1));
    assert!(told.take_changed());

    // the same list and index told again, as after a reload that changed nothing
    tell_layouts(&mut told, &br_us, 1);
    assert!(!told.take_changed());

    let fr = [layout("fr", "", "French")];
    tell_layouts(&mut told, &fr, 0);
    assert_eq!((told.layouts(), told.active_layout()), (&fr[..], Some(0)));
    assert!(told.take_changed());
}

#[test]
fn each_monitors_serial_makes_its_id_as_koema_comp_toml_names_it() {
    let mut told = Told::<u32>::default();
    assert_eq!(
        told.monitor_id(&1, "DP-1", "Dell", "U2720Q"),
        None,
        "not told yet"
    );
    assert!(!told.take_changed());

    told.output_serial(1, "TESTSERIAL01".into());
    told.output_serial(2, String::new());
    assert!(told.take_changed());
    assert_eq!(told.serial(&1), Some("TESTSERIAL01"));
    assert_eq!(told.serial(&2), Some(""));
    assert_eq!(
        told.monitor_id(&1, "DP-1", "Dell", "U2720Q"),
        Some(MonitorId::Edid {
            make: "Dell".into(),
            model: "U2720Q".into(),
            serial: "TESTSERIAL01".into()
        })
    );
    assert_eq!(
        told.monitor_id(&2, "HDMI-A-1", "Dell", "U2720Q"),
        Some(MonitorId::Connector("HDMI-A-1".into())),
        "without a serial, by its connector"
    );

    told.output_serial(1, "TESTSERIAL01".into());
    assert!(!told.take_changed(), "the same serial again");
}
