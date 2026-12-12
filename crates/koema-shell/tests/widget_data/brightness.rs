//! "Dados dos widgets": the brightness of a screen the system dims, fed what the kernel's
//! files would say.

use koema_shell::brightness::{
    Backlight, MIN_PERCENT, backlight, floor, percent, rank, shown, slid, stands_for,
};

fn of(value: u32, max: u32) -> Backlight {
    backlight("intel_backlight", &value.to_string(), &max.to_string()).expect("a backlight")
}

#[test]
fn files_that_are_no_backlight_give_none() {
    assert_eq!(of(120, 400).name, "intel_backlight");
    // as the kernel writes them, with a line's end
    assert_eq!(
        backlight("a", "120\n", "400\n"),
        Some(Backlight {
            name: "a".into(),
            value: 120,
            max: 400
        })
    );
    for (brightness, max) in [
        ("", "400"),
        ("120", ""),
        ("x", "400"),
        ("120", "0"),
        ("401", "400"),
        ("-1", "400"),
    ] {
        assert_eq!(backlight("a", brightness, max), None, "{brightness:?} of {max:?}");
    }
    // the largest the kernel could say does not overflow
    let most = of(u32::MAX, u32::MAX);
    assert_eq!(percent(&most), 100);
    assert_eq!(slid(&most, 50.0), Some(u32::MAX / 2 + 1));
}

#[test]
fn of_several_backlights_the_kernels_order_is_firmware_platform_raw() {
    assert!(rank("firmware\n") < rank("platform") && rank("platform") < rank("raw"));
    assert!(rank("raw") < rank("") && rank("") == rank("something new"));
}

#[test]
fn the_value_is_shown_in_percent_and_the_slider_never_asks_for_less_than_the_floor() {
    assert_eq!(percent(&of(0, 400)), 0);
    assert_eq!(percent(&of(120, 400)), 30);
    assert_eq!(percent(&of(400, 400)), 100);
    assert_eq!(percent(&of(1, 3)), 33);
    assert_eq!(percent(&of(2, 3)), 67);

    assert_eq!(floor(400), 20);
    assert_eq!(floor(255), 13, "rounded up");
    assert_eq!(floor(7), 1);
    assert_eq!(floor(1), 1, "never 0");
    assert_eq!(MIN_PERCENT, 5);

    let at = of(120, 400);
    assert_eq!(slid(&at, 50.0), Some(200));
    assert_eq!(slid(&at, 30.0), None, "there already");
    assert_eq!(slid(&at, 0.0), Some(20), "the floor, never 0");
    assert_eq!(slid(&at, 3.0), Some(20));
    assert_eq!(slid(&at, 100.0), Some(400));
    assert_eq!(slid(&at, 250.0), Some(400));
    assert_eq!(slid(&at, -5.0), Some(20));
    // already at the floor: nothing to ask
    assert_eq!(slid(&of(20, 400), 0.0), None);
}

#[test]
fn a_backlight_of_few_steps_does_not_fight_the_finger() {
    // seven steps: the slider at 40% stands for step 3, which reads back as 43%
    let coarse = of(3, 7);
    assert_eq!(percent(&coarse), 43);
    assert!(stands_for(&coarse, 40.0) && stands_for(&coarse, 43.0) && stands_for(&coarse, 45.0));
    assert!(!stands_for(&coarse, 55.0) && !stands_for(&coarse, 30.0));
    assert_eq!(slid(&coarse, 45.0), None);
    assert_eq!(slid(&coarse, 55.0), Some(4));
    assert_eq!(slid(&coarse, 0.0), Some(1));
}

#[test]
fn the_row_says_why_the_slider_takes_no_finger() {
    let at = of(120, 400);
    let live = shown(&at, true, false);
    assert_eq!(
        (live.percent, live.text.as_str(), live.enabled, live.why.as_str()),
        (30, "30%", true, "")
    );
    let refused = shown(&at, true, true);
    assert!(!refused.enabled);
    assert_eq!(refused.why, "O sistema não deixou mudar o brilho desta tela");
    let absent = shown(&at, false, false);
    assert!(!absent.enabled);
    assert_eq!(absent.why, "O serviço de sessão (logind) não está rodando");
    // set from outside below the floor: shown as it is
    assert_eq!(shown(&of(0, 400), true, false).text, "0%");
}

/// A brightness key asks for 5% of the maximum more or less (a step at least), from
/// where the last one headed, never below the floor nor above the maximum, and nothing there.
#[test]
fn a_brightness_key_is_five_percent_a_step_between_the_floor_and_the_maximum() {
    use koema_shell::brightness::keyed;
    let light = of(120, 400);
    assert_eq!(keyed(&light, 120, true), Some(140));
    assert_eq!(keyed(&light, 120, false), Some(100));
    assert_eq!(keyed(&light, 390, true), Some(400));
    assert_eq!(keyed(&light, 400, true), None, "the maximum");
    assert_eq!(
        keyed(&light, 30, false),
        Some(floor(400)),
        "no lower than the floor"
    );
    assert_eq!(keyed(&light, floor(400), false), None, "the floor");
    // a screen of few steps still moves a step
    let coarse = of(5, 10);
    assert_eq!(keyed(&coarse, 5, true), Some(6));
    assert_eq!(keyed(&coarse, 5, false), Some(4));
    assert_eq!(keyed(&coarse, 1, false), None, "the floor of a coarse screen");
}
