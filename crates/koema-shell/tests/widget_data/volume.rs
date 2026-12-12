//! The Ilha's volume Widget, fed what a sound server reports as plain values: what it shows for
//! a volume, a mute and no output, and what the wheel and a click ask the server for.

use koema_shell::volume::{
    NORMAL, Output, Shown, clicked, mute_label, output, scrolled, shown, slid, slider,
};

fn at(percent: u32, muted: bool) -> Option<Output> {
    Some(Output { percent, muted })
}

#[test]
fn the_default_output_shows_its_volume_in_percent() {
    assert_eq!(
        output("alsa_output.pci", &[NORMAL * 2 / 5; 2], false),
        at(40, false)
    );
    assert_eq!(
        shown(at(40, false).as_ref()),
        Shown {
            text: "40%".into(),
            icon: "audio-volume-medium-symbolic",
            tooltip: "Volume: 40%".into(),
            muted: false,
            output: true,
        }
    );
    assert_eq!(shown(at(0, false).as_ref()).text, "0%");
    assert_eq!(shown(at(100, false).as_ref()).icon, "audio-volume-high-symbolic");
    assert_eq!(shown(at(10, false).as_ref()).icon, "audio-volume-low-symbolic");
}

#[test]
fn a_muted_output_shows_it_is_muted() {
    assert_eq!(output("a", &[NORMAL; 2], true), at(100, true));
    assert_eq!(
        shown(at(40, true).as_ref()),
        Shown {
            text: "40%".into(),
            icon: "audio-volume-muted-symbolic",
            tooltip: "Volume: 40%, mudo".into(),
            muted: true,
            output: true,
        }
    );
}

#[test]
fn a_volume_above_100_set_by_another_program_shows_as_it_is() {
    assert_eq!(output("a", &[NORMAL * 3 / 2; 2], false), at(150, false));
    assert_eq!(shown(at(150, false).as_ref()).text, "150%");
}

#[test]
fn with_channels_at_different_volumes_it_shows_the_highest() {
    assert_eq!(output("a", &[NORMAL / 4, NORMAL * 3 / 5], false), at(60, false));
}

#[test]
fn without_an_output_it_is_dimmed_with_the_no_sound_icon_and_says_so() {
    // the server's own stand-ins when there is no real output: its dummy, or nothing found
    assert_eq!(output("auto_null", &[NORMAL; 2], false), None);
    assert_eq!(output("@DEFAULT_SINK@", &[], false), None);
    assert_eq!(
        shown(None),
        Shown {
            text: String::new(),
            icon: "action-unavailable-symbolic",
            tooltip: "Nenhuma saída de som".into(),
            muted: false,
            output: false,
        }
    );
}

#[test]
fn the_wheel_moves_5_percent_a_step_and_stops_at_100() {
    // wheel up is a negative step, as GTK counts it
    assert_eq!(scrolled(at(40, false).as_ref(), -1), Some(45));
    assert_eq!(scrolled(at(40, false).as_ref(), 1), Some(35));
    assert_eq!(scrolled(at(40, false).as_ref(), -2), Some(50));
    assert_eq!(scrolled(at(97, false).as_ref(), -1), Some(100));
    assert_eq!(scrolled(at(100, false).as_ref(), -1), None);
    assert_eq!(scrolled(at(3, false).as_ref(), 1), Some(0));
    assert_eq!(scrolled(at(0, false).as_ref(), 1), None);
    // muted, it still changes the volume underneath
    assert_eq!(scrolled(at(40, true).as_ref(), -1), Some(45));
}

#[test]
fn above_100_wheel_up_does_nothing_and_wheel_down_lowers_5_percent() {
    assert_eq!(scrolled(at(150, false).as_ref(), -1), None);
    assert_eq!(scrolled(at(150, false).as_ref(), 1), Some(145));
}

#[test]
fn a_click_mutes_and_another_unmutes() {
    assert_eq!(clicked(at(40, false).as_ref()), Some(true));
    assert_eq!(clicked(at(40, true).as_ref()), Some(false));
}

#[test]
fn without_an_output_the_wheel_and_the_click_do_nothing() {
    assert_eq!(scrolled(None, -1), None);
    assert_eq!(scrolled(None, 1), None);
    assert_eq!(clicked(None), None);
}

/// The slider of the Ajustes rápidos stands where the output is, at the end
/// for a volume above 100%, and moving it asks for the whole percent it is at, or for nothing.
#[test]
fn the_slider_of_the_ajustes_rapidos_stands_at_the_volume_and_asks_for_where_it_is_moved() {
    assert_eq!(slider(at(40, false).as_ref()), 40.0);
    assert_eq!(slider(at(150, true).as_ref()), 100.0);
    assert_eq!(slider(None), 0.0);

    assert_eq!(slid(at(40, false).as_ref(), 62.4), Some(62));
    assert_eq!(slid(at(40, false).as_ref(), 0.0), Some(0));
    assert_eq!(slid(at(40, false).as_ref(), 250.0), Some(100));
    assert_eq!(slid(at(40, false).as_ref(), 40.3), None, "where it already is");
    // moved by the Painel itself to the end, for a volume above 100%: nothing asked
    assert_eq!(slid(at(150, false).as_ref(), 100.0), None);
    assert_eq!(slid(at(150, false).as_ref(), 80.0), Some(80));
    assert_eq!(slid(None, 50.0), None);
}

#[test]
fn the_button_that_mutes_is_named_by_what_a_click_does() {
    assert_eq!(mute_label(false), "Silenciar");
    assert_eq!(mute_label(true), "Ativar o som");
}

use koema_shell::volume::{FALLBACK_ICON, MAX_NAME, Stream, app, device};

fn stream(name: Option<&str>) -> Stream<'_> {
    Stream {
        name,
        has_volume: true,
        volume_writable: true,
        ..Stream::default()
    }
}

#[test]
fn a_device_lists_by_its_description_and_leaves_out_the_dummy_and_the_monitors() {
    let listed = device(
        "alsa_output.pci",
        Some("Caixas"),
        &[NORMAL / 2, NORMAL],
        true,
        false,
    )
    .unwrap();
    assert_eq!(
        (
            listed.name.as_str(),
            listed.description.as_str(),
            listed.percent,
            listed.muted,
            listed.default
        ),
        ("alsa_output.pci", "Caixas", 100, true, false)
    );
    assert_eq!(device("auto_null", Some("Dummy"), &[NORMAL], false, false), None);
    assert_eq!(
        device("a.monitor", Some("Monitor of a"), &[NORMAL], false, true),
        None
    );
}

#[test]
fn a_device_without_a_description_is_named_by_its_name_and_text_from_the_server_is_cut_and_plain() {
    assert_eq!(
        device("mic1", None, &[], false, false).unwrap().description,
        "mic1"
    );
    assert_eq!(
        device("mic1", Some("  \n "), &[], false, false)
            .unwrap()
            .description,
        "mic1"
    );
    let long = "x".repeat(MAX_NAME + 20);
    let cut = device("n", Some(&long), &[], false, false).unwrap();
    assert_eq!(
        cut.description.chars().count(),
        MAX_NAME + 1,
        "the letters, and the ellipsis"
    );
    assert!(cut.description.ends_with('…'));
    // the name is the key the setters take: never cut
    assert_eq!(device(&long, None, &[], false, false).unwrap().name, long);
    assert_eq!(
        device("n", Some("Fone\n<b>x</b>\u{7}"), &[], false, false)
            .unwrap()
            .description,
        "Fone <b>x</b>"
    );
}

#[test]
fn an_app_shows_its_name_and_icon_and_the_loudest_channel() {
    let stream = Stream {
        icon_name: Some("firefox"),
        ..stream(Some("Firefox"))
    };
    let row = app(7, stream, &[NORMAL / 4, NORMAL / 2], true);
    assert_eq!(
        (
            row.index,
            row.name.as_str(),
            row.icon.as_str(),
            row.percent,
            row.muted,
            row.adjustable
        ),
        (7, "Firefox", "firefox", 50, true, true)
    );
}

#[test]
fn an_app_without_a_name_is_named_by_its_stream_and_with_neither_by_a_generic_name() {
    let titled = Stream {
        media_name: Some("Playback"),
        ..stream(None)
    };
    assert_eq!(app(1, titled, &[NORMAL], false).name, "Playback");
    let blank = Stream {
        media_name: Some(" "),
        ..stream(Some(""))
    };
    assert_eq!(app(1, blank, &[NORMAL], false).name, "Aplicativo");
    assert_eq!(app(1, stream(None), &[NORMAL], false).name, "Aplicativo");
}

#[test]
fn an_icon_that_is_not_a_plain_name_falls_back() {
    let icon = |icon| {
        app(
            1,
            Stream {
                icon_name: icon,
                ..stream(Some("x"))
            },
            &[],
            false,
        )
        .icon
    };
    assert_eq!(icon(None), FALLBACK_ICON);
    assert_eq!(icon(Some("")), FALLBACK_ICON);
    assert_eq!(icon(Some("/etc/passwd")), FALLBACK_ICON);
    assert_eq!(icon(Some("../x")), FALLBACK_ICON);
    assert_eq!(icon(Some(".hidden")), FALLBACK_ICON);
    let long = "a".repeat(101);
    assert_eq!(icon(Some(&long)), FALLBACK_ICON);
    assert_eq!(
        icon(Some("org.mozilla.firefox-esr_1+2")),
        "org.mozilla.firefox-esr_1+2"
    );
}

#[test]
fn a_stream_whose_volume_cannot_be_written_stays_without_a_slider() {
    let fixed = |has_volume, volume_writable| {
        let stream = Stream {
            has_volume,
            volume_writable,
            ..stream(Some("x"))
        };
        app(1, stream, &[NORMAL], false).adjustable
    };
    assert!(fixed(true, true));
    assert!(!fixed(true, false));
    assert!(!fixed(false, true));
}
