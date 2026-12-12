//! "Dados dos widgets": what `ddcutil` reports of the monitors that answer over the cable, in
//! the shape both its version 2.2 and 3.0 print, with invented monitors.

use koema_shell::brightness::{
    Backlight,
    ddc::{Display, Monitor, displays, labels, luminance},
};

/// `ddcutil detect --terse`, of version 3.0: a monitor that answers, one that does not, and
/// another that answers.
const DETECT: &str = "Display 1
   I2C bus:          /dev/i2c-5
   DRM connector:    card1-DP-1
   drm_connector_id: 779
   Monitor:          ACM:Tela Grande 27:SN0001

Invalid display
   I2C bus:          /dev/i2c-6
   DRM connector:    card1-HDMI-A-1
   drm_connector_id: 790
   Monitor:          XYZ:Sem Cabo:SN0002

Display 2
   I2C bus:          /dev/i2c-12
   DRM connector:    card1-DP-3
   drm_connector_id: 801
   Monitor:          ACM:Tela Grande 27:SN0003
";

fn display(bus: u32, connector: &str, model: &str) -> Display {
    Display {
        bus,
        connector: connector.into(),
        model: model.into(),
    }
}

fn monitor(bus: u32, connector: &str, model: &str) -> Monitor {
    Monitor {
        display: display(bus, connector, model),
        light: Backlight {
            name: connector.into(),
            value: 50,
            max: 100,
        },
    }
}

#[test]
fn the_monitors_that_answer_are_read_and_the_others_skipped() {
    assert_eq!(
        displays(DETECT),
        [
            display(5, "DP-1", "Tela Grande 27"),
            display(12, "DP-3", "Tela Grande 27")
        ]
    );
    // version 2.2 may not say the connector, nor its number
    let older = "Display 1\n   I2C bus:          /dev/i2c-3\n   Monitor:          ACM:Antiga:SN\n";
    assert_eq!(displays(older), [display(3, "", "Antiga")]);
    // a model with nothing in it, and a connector without a card before it
    let odd =
        "Display 1\n   I2C bus:          /dev/i2c-3\n   DRM connector:    DP-2\n   Monitor:          ::\n";
    assert_eq!(displays(odd), [display(3, "DP-2", "")]);

    // nothing that answers, and what is no report at all
    for nothing in [
        "",
        "No displays found\n",
        "Invalid display\n   I2C bus:          /dev/i2c-6\n",
        "Display one\n   I2C bus:          /dev/i2c-6\n",
        // a block without a bus, or with one that is no number, is no monitor
        "Display 1\n   Monitor:          ACM:Sem barramento:SN\n",
        "Display 1\n   I2C bus:          /dev/i2c-x\n   Monitor:          ACM:Tela:SN\n",
        "Display 1\n   I2C bus:          /dev/ttyS0\n",
        "command not found",
    ] {
        assert_eq!(displays(nothing), [], "{nothing:?}");
    }
}

#[test]
fn the_brightness_is_the_one_terse_line_or_nothing() {
    assert_eq!(luminance("VCP 10 C 90 100\n"), Some((90, 100)));
    assert_eq!(luminance("VCP 10 C 0 255"), Some((0, 255)));
    assert_eq!(luminance("\nVCP 10 C 7 7\n\n"), Some((7, 7)));
    // the program may say first which options it took from its configuration file
    assert_eq!(
        luminance(
            "Applying ddcutil options from /home/alguem/.config/ddcutil/ddcutilrc: --sleep-multiplier 1.0\nVCP 10 C 90 100\n"
        ),
        Some((90, 100))
    );
    for nothing in [
        "",
        "Display not found\n",
        "No monitor detected on bus /dev/i2c-4\n",
        "VCP 10 ERR\n",
        "VCP 12 C 50 100\n",
        "VCP 10 C 50\n",
        "VCP 10 C 50 100 7\n",
        "VCP 10 C 101 100\n",
        "VCP 10 C 0 0\n",
        "VCP 10 C -1 100\n",
        "VCP 10 CNC x00 x00 x00 x00\n",
        // the long report, which is not what is asked for
        "VCP code 0x10 (Brightness                    ): current value =    90, max value =   100\n",
        "VCP 10 C 90 100\nVCP 10 C 80 100\n",
    ] {
        assert_eq!(luminance(nothing), None, "{nothing:?}");
    }
}

#[test]
fn a_monitor_is_called_by_its_model_and_by_its_connector_too_when_two_are_alike() {
    assert_eq!(
        labels(&[monitor(5, "DP-1", "Tela Grande 27")]),
        ["Tela Grande 27"]
    );
    assert_eq!(
        labels(&[
            monitor(5, "DP-1", "Tela Grande 27"),
            monitor(12, "DP-3", "Tela Grande 27"),
            monitor(13, "HDMI-A-1", "Outra"),
        ]),
        ["Tela Grande 27 (DP-1)", "Tela Grande 27 (DP-3)", "Outra"]
    );
    assert_eq!(
        labels(&[
            monitor(5, "DP-1", ""),
            monitor(6, "", "Só modelo"),
            monitor(7, "", "")
        ]),
        ["DP-1", "Só modelo", "Monitor 7"]
    );
    assert_eq!(labels(&[]), Vec::<String>::new());
}
