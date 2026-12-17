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

use koema_shell::volume::{Mixer, device_icon, level_icon, percent_text};

fn listed(name: &str, description: &str, default: bool) -> koema_shell::volume::Device {
    koema_shell::volume::Device {
        default,
        ..device(name, Some(description), &[NORMAL / 2], false, false).unwrap()
    }
}

/// What the Painel do volume shows as in use is what the server uses by default; with none
/// marked, or no server, nothing is in use and it says so instead of showing a control.
#[test]
fn the_painel_shows_the_servers_default_output_and_input_as_the_one_in_use() {
    let mixer = Mixer {
        server: Some(true),
        outputs: vec![listed("a", "Alto-falantes", false), listed("b", "Fones", true)],
        inputs: vec![listed("m", "Microfone interno", true)],
        apps: vec![],
        recorders: vec![],
    };
    assert_eq!(mixer.output().map(|d| d.description.as_str()), Some("Fones"));
    assert_eq!(mixer.input().map(|d| d.name.as_str()), Some("m"));
    // listed, none marked: the server's default is a device it does not have
    let unmarked = Mixer {
        outputs: vec![listed("a", "Alto-falantes", false)],
        ..mixer.clone()
    };
    assert_eq!(unmarked.output(), None);
    assert_eq!(Mixer::default().output(), None);
    assert_eq!(Mixer::default().input(), None);
}

#[test]
fn the_mute_button_shows_the_level_and_the_percent_is_what_the_server_says() {
    assert_eq!(level_icon(40, false, false), "audio-volume-medium-symbolic");
    assert_eq!(level_icon(100, false, false), "audio-volume-high-symbolic");
    assert_eq!(level_icon(10, false, false), "audio-volume-low-symbolic");
    assert_eq!(level_icon(40, true, false), "audio-volume-muted-symbolic");
    assert_eq!(level_icon(0, false, false), "audio-volume-muted-symbolic");
    assert_eq!(
        level_icon(40, false, true),
        "microphone-sensitivity-medium-symbolic"
    );
    assert_eq!(
        level_icon(40, true, true),
        "microphone-sensitivity-muted-symbolic"
    );
    assert_eq!(percent_text(40), "40%");
    // above 100% as it is: the slider stops at the end, the number does not lie
    assert_eq!(percent_text(150), "150%");
}

#[test]
fn a_device_gets_the_icon_of_what_its_name_and_description_say_it_is() {
    let icon = |name: &str, description: &str, input| device_icon(&listed(name, description, false), input);
    assert_eq!(
        icon(
            "alsa_output.pci-0000_00_1f.3.analog-stereo",
            "Alto-falantes",
            false
        ),
        "audio-speakers-symbolic"
    );
    assert_eq!(
        icon("alsa_output.pci.hdmi-stereo", "HDMI / DisplayPort", false),
        "video-display-symbolic"
    );
    assert_eq!(
        icon("alsa_output.pci.analog-stereo", "Fones de ouvido", false),
        "audio-headphones-symbolic"
    );
    assert_eq!(
        icon("alsa_output.usb.analog", "Headphones", false),
        "audio-headphones-symbolic"
    );
    assert_eq!(
        icon("bluez_output.AA_BB.1", "BT-100", false),
        "audio-headphones-symbolic"
    );
    assert_eq!(
        icon("alsa_input.pci.analog-stereo", "Microfone interno", true),
        "audio-input-microphone-symbolic"
    );
    assert_eq!(
        icon("alsa_input.usb.mono", "Webcam C920", true),
        "camera-web-symbolic"
    );
    assert_eq!(
        icon("bluez_input.AA_BB", "Headset", true),
        "audio-headset-symbolic"
    );
}

/// A device with its port in use and its card, as the server says them.
fn found_at(
    name: &str,
    description: &str,
    port: Option<&str>,
    card: Option<&str>,
) -> koema_shell::volume::Device {
    listed(name, description, false).found_at(port, card)
}

/// Two devices with one description are two rows that read the same: each says what tells it from
/// the others of its description, and a device whose description is its own says nothing more.
#[test]
fn devices_of_one_description_are_told_apart_and_the_others_are_left_alone() {
    use koema_shell::volume::told_apart;
    // no twins: nothing to add
    assert_eq!(
        told_apart(&[
            found_at("a", "Alto-falantes", Some("Speakers"), Some("Card")),
            found_at("b", "Fones", None, None),
        ]),
        [None, None]
    );
    assert_eq!(told_apart(&[]), Vec::<Option<String>>::new());
    // twins: their ports, when those differ
    assert_eq!(
        told_apart(&[
            found_at("a", "HDMI", Some("HDMI 1"), Some("HDA")),
            found_at("b", "HDMI", Some("HDMI 2"), Some("HDA")),
            found_at("c", "Fones", None, None),
        ]),
        [Some("HDMI 1".to_owned()), Some("HDMI 2".to_owned()), None]
    );
    // the same port: the cards
    assert_eq!(
        told_apart(&[
            found_at("a", "Analógico", Some("Fones"), Some("Placa A")),
            found_at("b", "Analógico", Some("Fones"), Some("Placa B")),
        ]),
        [Some("Placa A".to_owned()), Some("Placa B".to_owned())]
    );
    // a port that only one has, or two cards that read the same, tell nothing: the next thing does
    assert_eq!(
        told_apart(&[
            found_at("alsa_output.usb-1", "Headset", Some("Fones"), Some("USB")),
            found_at("alsa_output.usb-2", "Headset", None, Some("USB")),
        ]),
        [
            Some("alsa_output.usb-1".to_owned()),
            Some("alsa_output.usb-2".to_owned())
        ]
    );
    // names that differ only at their end, past where a name is cut: still told apart
    let long =
        "alsa_output.usb-Fabricante_Com_Um_Nome_Bem_Comprido_De_Fone_De_Ouvido_Sem_Fio-00.analog-stereo";
    let told = told_apart(&[
        found_at(long, "Headset", None, None),
        found_at(&long.replace("-00.", "-01."), "Headset", None, None),
    ]);
    assert_eq!(told[0].as_deref(), Some(long));
    assert_eq!(told[1].as_deref(), Some(long.replace("-00.", "-01.").as_str()));
    // three of a kind: what differs in all three, not in two of them
    assert_eq!(
        told_apart(&[
            found_at("a", "Saída", Some("P"), Some("1")),
            found_at("b", "Saída", Some("P"), Some("2")),
            found_at("c", "Saída", Some("Q"), Some("3")),
        ]),
        [Some("1".to_owned()), Some("2".to_owned()), Some("3".to_owned())]
    );
}

/// The port and the card are the server's text: one plain line, cut, and nothing when blank.
#[test]
fn the_port_and_the_card_are_plain_text_and_blank_ones_are_none() {
    let device = found_at("a", "x", Some("  Fone\n<b>1</b> "), Some(" "));
    assert_eq!(device.port.as_deref(), Some("Fone <b>1</b>"));
    assert_eq!(device.card, None);
}

use koema_shell::volume::{Recorder, recorder, who};

#[test]
fn a_program_is_named_and_pictured_by_one_rule_for_what_it_plays_and_what_it_records() {
    // the Painel do volume's row and the privacy Widget's say the same of one stream
    let stream = Stream {
        icon_name: Some("firefox"),
        media_name: Some("Playback"),
        ..stream(Some("Firefox"))
    };
    assert_eq!(who(stream), ("Firefox".to_owned(), "firefox".to_owned()));
    let row = app(1, stream, &[NORMAL], false);
    assert_eq!((row.name, row.icon), who(stream));
    // a stream that names neither, nor an icon: never another program's
    assert_eq!(
        who(Stream::default()),
        ("Aplicativo".to_owned(), FALLBACK_ICON.to_owned())
    );
}

#[test]
fn a_recording_stream_has_its_programs_name_and_icon_and_says_if_it_is_paused_or_a_monitor() {
    let stream = Stream {
        icon_name: Some("zoom"),
        ..stream(Some("Zoom"))
    };
    assert_eq!(
        recorder(9, stream, false, false),
        Recorder {
            index: 9,
            name: "Zoom".into(),
            icon: "zoom".into(),
            corked: false,
            monitor: false,
        }
    );
    let paused = recorder(9, Stream::default(), true, true);
    assert!(paused.corked && paused.monitor);
    assert_eq!(
        (paused.name.as_str(), paused.icon.as_str()),
        ("Aplicativo", FALLBACK_ICON)
    );
}
