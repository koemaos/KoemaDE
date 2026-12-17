//! "Koema Comp sem tela": the arrangement of monitors in `koema-comp.toml`, applied when the file is
//! saved and when the set of monitors plugged in changes. The real session's glue is played by
//! [`follow`], which does what `tty.rs` does with [`State::wanted_mode`].

mod common;

use std::path::{Path, PathBuf};

use koema_comp::{
    State,
    arrangement::{Connected, fastest},
};
use smithay::{
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    utils::{Logical, Rectangle, Transform},
};

use common::*;

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn geometry(koema_comp: &Headless, output: &Output) -> Rectangle<i32, Logical> {
    koema_comp.state.space.output_geometry(output).unwrap()
}

fn scale(output: &Output) -> f64 {
    output.current_scale().fractional_scale()
}

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("arrangement-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Saves `text` as `dir`'s koema-comp.toml and has Koema Comp read it, as when the file is saved.
fn save(koema_comp: &mut Headless, dir: &Path, text: &str) {
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    koema_comp.state.load_config(dir);
}

/// One `[[arrangement.monitor]]` of a headless monitor (make Koema, model Headless).
fn headless(serial: &str, rest: &str) -> String {
    format!(
        "[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"{serial}\"\n{rest}\n"
    )
}

/// The first monitor (1280x720) and a second one, "1" (1920x1080), side by side.
fn two_monitors() -> (Headless, Output, Output) {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_monitor("1", (1920, 1080));
    (koema_comp, first, second)
}

#[test]
fn saving_an_arrangement_moves_the_monitors_with_their_windows_and_areas() {
    let dir = config_dir("moves");
    let (mut koema_comp, first, second) = two_monitors();
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));
    koema_comp.motion(1500.0, 100.0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 1380, 100);
    koema_comp.chord(&NEW);
    assert_eq!(workspaces(&koema_comp, &second), (2, 1));

    // the second above, the first under it
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 320\ny = 1080"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(koema_comp.state.config_errors, vec![]);
    assert_eq!(geometry(&koema_comp, &second), rect(0, 0, 1920, 1080));
    assert_eq!(geometry(&koema_comp, &first), rect(320, 1080, 1280, 720));
    assert_eq!(workspaces(&koema_comp, &second), (2, 1), "its Áreas stay with it");
    assert_eq!(workspaces(&koema_comp, &first), (1, 0));
    // the window of its hidden Área comes back at its place on it
    koema_comp.motion(100.0, 100.0);
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(koema_comp.geometry(&app), rect(100, 100, 400, 300));
}

#[test]
fn saving_a_scale_changes_it_and_taking_it_out_brings_back_the_automatic_one() {
    let dir = config_dir("scale");
    let (mut koema_comp, first, second) = two_monitors();
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0"),
        headless("1", "x = 1280\ny = 0\nscale = 2")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!((scale(&first), scale(&second)), (1.0, 2.0));
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 960, 540));

    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0"),
        headless("1", "x = 1280\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    // these monitors give no size in millimetres: their automatic scale is 1
    assert_eq!(scale(&second), 1.0);
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));
}

#[test]
fn each_set_of_monitors_has_its_own_arrangement() {
    let dir = config_dir("sets");
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let text = format!(
        "[[arrangement]]\n{}\n[[arrangement]]\n{}{}",
        headless("0", "scale = 1.5"),
        headless("0", "x = 0\ny = 1080\nscale = 1"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!(scale(&first), 1.5, "alone");

    let second = koema_comp.add_monitor("1", (1920, 1080));
    assert_eq!(scale(&first), 1.0, "with the second");
    assert_eq!(geometry(&koema_comp, &first), rect(0, 1080, 1280, 720));
    assert_eq!(geometry(&koema_comp, &second), rect(0, 0, 1920, 1080));

    koema_comp.state.remove_output(&second);
    assert_eq!(scale(&first), 1.5, "alone again");
    assert_eq!(geometry(&koema_comp, &first).loc, (0, 0).into());
}

#[test]
fn a_set_the_file_does_not_know_comes_side_by_side_at_the_automatic_scale() {
    let dir = config_dir("unknown");
    let (mut koema_comp, first, second) = two_monitors();
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 1080\nscale = 2"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!(scale(&first), 2.0);

    let third = koema_comp.add_monitor("2", (1280, 720));
    assert_eq!(scale(&first), 1.0);
    assert_eq!(geometry(&koema_comp, &first), rect(0, 0, 1280, 720));
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));
    assert_eq!(geometry(&koema_comp, &third), rect(3200, 0, 1280, 720));
}

#[test]
fn an_impossible_arrangement_is_an_error_and_the_one_in_force_stays() {
    let dir = config_dir("impossible");
    let (mut koema_comp, first, second) = two_monitors();
    let good = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 1080"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &good);
    let in_force = (geometry(&koema_comp, &first), geometry(&koema_comp, &second));
    assert_eq!(in_force, (rect(0, 1080, 1280, 720), rect(0, 0, 1920, 1080)));

    let file = dir.join("koema-comp.toml");
    let error = |line, reason: &str| koema_config::FileError {
        file: file.clone(),
        line: Some(line),
        reason: format!("arrangement: {reason}"),
    };
    // the first, at scale 1.5, is 854 logical pixels wide: it reaches into the second
    let overlapping = format!(
        "[keyboard]\nrepeat_rate = 30\n\n[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0\nscale = 1.5"),
        headless("1", "x = 853\ny = 0")
    );
    save(&mut koema_comp, &dir, &overlapping);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![error(4, "os monitores headless-1 e headless-0 se sobrepõem")]
    );
    assert_eq!(
        (geometry(&koema_comp, &first), geometry(&koema_comp, &second)),
        in_force
    );
    assert_eq!(scale(&first), 1.0);

    // touching is not overlapping
    let touching = overlapping.replace("x = 853", "x = 854");
    save(&mut koema_comp, &dir, &touching);
    assert_eq!(koema_comp.state.config_errors, vec![]);
    assert_eq!(geometry(&koema_comp, &second), rect(854, 0, 1920, 1080));

    save(&mut koema_comp, &dir, &good);
    let unoffered = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 1080\nwidth = 1024\nheight = 768"),
        headless("1", "x = 0\ny = 0")
    );
    save(&mut koema_comp, &dir, &unoffered);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![error(1, "o monitor headless-0 não oferece o modo 1024x768")]
    );
    assert_eq!(
        (geometry(&koema_comp, &first), geometry(&koema_comp, &second)),
        in_force
    );

    // all off is the file's error, found before
    let all_off = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "enabled = false"),
        headless("1", "enabled = false\nx = 5000")
    );
    save(&mut koema_comp, &dir, &all_off);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![error(1, "todos os monitores do conjunto estão desligados")]
    );
    assert_eq!(
        (geometry(&koema_comp, &first), geometry(&koema_comp, &second)),
        in_force
    );
}

#[test]
fn the_scale_option_wins_over_the_file() {
    let dir = config_dir("option");
    let mut koema_comp = Headless::new();
    koema_comp.state.chosen_scales.insert("headless-1".into(), 2.5);
    let second = koema_comp.add_monitor("1", (1920, 1080));
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0\nscale = 2"),
        headless("1", "x = 1280\ny = 0\nscale = 1.5")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!((scale(&koema_comp.output), scale(&second)), (2.0, 2.5));
}

#[test]
fn an_arrangement_monitors_plugged_in_later_cannot_show_is_an_error_while_they_are_there() {
    let dir = config_dir("later");
    let mut koema_comp = Headless::new();
    let headless_0 = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless_0);
    // read before any monitor is found, as Koema Comp starts
    let overlapping = format!(
        "[[arrangement]]\n{}{}",
        headless("0", "x = 0\ny = 0"),
        headless("1", "x = 100\ny = 0")
    );
    save(&mut koema_comp, &dir, &overlapping);
    assert_eq!(koema_comp.state.config_errors, vec![]);

    let first = koema_comp.add_monitor("0", OUTPUT_SIZE);
    let second = koema_comp.add_monitor("1", (1920, 1080));
    let error = |line| koema_config::FileError {
        file: dir.join("koema-comp.toml"),
        line: Some(line),
        reason: "arrangement: os monitores headless-1 e headless-0 se sobrepõem".into(),
    };
    assert_eq!(koema_comp.state.config_errors, vec![error(1)]);
    assert_eq!(
        geometry(&koema_comp, &first),
        rect(0, 0, 1280, 720),
        "side by side"
    );
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 1920, 1080));

    // saving another key, the error stays, once
    save(
        &mut koema_comp,
        &dir,
        &format!("[keyboard]\nrepeat_rate = 30\n\n{overlapping}"),
    );
    assert_eq!(koema_comp.state.config_errors, vec![error(4)]);
    save(
        &mut koema_comp,
        &dir,
        &format!("[keyboard]\nrepeat_rate = 40\n\n{overlapping}"),
    );
    assert_eq!(koema_comp.state.config_errors, vec![error(4)]);

    // with the second unplugged, the set is another and the error goes
    koema_comp.state.remove_output(&second);
    assert_eq!(koema_comp.state.config_errors, vec![]);
}

#[test]
fn in_the_window_mode_only_the_scale_applies() {
    let dir = config_dir("window");
    let mut koema_comp = Headless::new();
    koema_comp.state.window_mode = true;
    let first = koema_comp.output.clone();
    let second = koema_comp.add_monitor("1", (1920, 1080));
    let text = format!(
        "[[arrangement]]\n{}{}",
        headless(
            "0",
            "x = 0\ny = 1080\nwidth = 1024\nheight = 768\nenabled = false"
        ),
        headless("1", "x = 0\ny = 0\nscale = 2")
    );
    save(&mut koema_comp, &dir, &text);
    assert_eq!(
        koema_comp.state.config_errors,
        vec![],
        "the mode is not looked at"
    );
    assert_eq!(scale(&second), 2.0);
    assert_eq!(
        geometry(&koema_comp, &first),
        rect(0, 0, 1280, 720),
        "still side by side"
    );
    assert_eq!(geometry(&koema_comp, &second), rect(1280, 0, 960, 540));
}

fn mode(width: i32, height: i32, hz: i32) -> Mode {
    Mode {
        size: (width, height).into(),
        refresh: hz * 1000,
    }
}

/// A monitor on connector `name`, offering `modes`, the first preferred; `serial` empty when
/// its EDID gives none.
fn connected(name: &str, serial: &str, modes: Vec<Mode>) -> Connected {
    Connected {
        name: name.into(),
        properties: PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Plugged".into(),
            serial_number: serial.into(),
        },
        modes,
        preferred: 0,
    }
}

/// What the real session's glue does after a scan or a change of the file: each connected
/// monitor on in the mode Koema Comp wants, or off.
fn follow(state: &mut State) {
    for connected in state.connected.clone() {
        let output = state
            .space
            .outputs()
            .find(|o| o.name() == connected.name)
            .cloned();
        match (output, state.wanted_mode(&connected.name)) {
            (None, Some(index)) => {
                state.add_output(
                    connected.name.clone(),
                    connected.properties.clone(),
                    connected.modes[index],
                    Transform::Normal,
                );
            }
            (Some(output), None) => state.remove_output(&output),
            (Some(output), Some(index)) if output.current_mode() != Some(connected.modes[index]) => {
                state.change_output_mode(&output, connected.modes[index]);
            }
            _ => {}
        }
    }
    state.arrangement_changed = false;
}

#[test]
fn a_monitor_that_offers_no_mode_stays_off() {
    let mut koema_comp = real_session();
    let mut plugged = koema_comp.state.connected.clone();
    plugged.push(connected("HDMI-A-1", "H1", vec![]));
    koema_comp.state.set_connected(plugged);
    assert_eq!(koema_comp.state.wanted_mode("HDMI-A-1"), None);
    assert_eq!(koema_comp.state.wanted_mode("DP-1"), Some(0));
}

fn output(koema_comp: &Headless, name: &str) -> Option<Output> {
    koema_comp
        .state
        .space
        .outputs()
        .find(|o| o.name() == name)
        .cloned()
}

/// Koema Comp in a simulated real session: a monitor with a serial number on DP-1, offering three
/// modes, and the laptop's screen, which gives none, on eDP-1.
fn real_session() -> Headless {
    let mut koema_comp = Headless::new();
    let headless = koema_comp.output.clone();
    koema_comp.state.remove_output(&headless);
    koema_comp.state.set_connected(vec![
        connected(
            "DP-1",
            "D1",
            vec![mode(2560, 1440, 60), mode(1920, 1080, 60), mode(1920, 1080, 75)],
        ),
        connected("eDP-1", "", vec![mode(1920, 1200, 60)]),
    ]);
    follow(&mut koema_comp.state);
    koema_comp
}

const DP_1: &str = "[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Plugged\"\nserial = \"D1\"\n";
const EDP_1: &str = "[[arrangement.monitor]]\nconnector = \"eDP-1\"\n";

#[test]
fn the_mode_and_refresh_rate_change_to_one_the_monitor_offers() {
    let dir = config_dir("mode");
    let mut koema_comp = real_session();
    let dp = output(&koema_comp, "DP-1").unwrap();
    assert_eq!(dp.current_mode(), Some(mode(2560, 1440, 60)), "the preferred one");

    let text = format!(
        "[[arrangement]]\n{DP_1}x = 0\ny = 0\nwidth = 1920\nheight = 1080\nrefresh = 74.973\n\
         {EDP_1}x = 1920\ny = 0\n"
    );
    save(&mut koema_comp, &dir, &text);
    assert!(koema_comp.state.arrangement_changed);
    follow(&mut koema_comp.state);
    assert_eq!(dp.current_mode(), Some(mode(1920, 1080, 75)));
    let edp = output(&koema_comp, "eDP-1").unwrap();
    assert_eq!(geometry(&koema_comp, &edp), rect(1920, 0, 1920, 1200));

    // a refresh rate it does not offer at that size
    save(&mut koema_comp, &dir, &text.replace("74.973", "120"));
    assert_eq!(
        koema_comp.state.config_errors[0].reason,
        "arrangement: o monitor DP-1 não oferece o modo 1920x1080 a 120.000 Hz"
    );
    follow(&mut koema_comp.state);
    assert_eq!(dp.current_mode(), Some(mode(1920, 1080, 75)));
}

#[test]
fn a_monitor_turned_off_by_the_file_takes_its_areas_away_and_stays_off() {
    let dir = config_dir("off");
    let mut koema_comp = real_session();
    let edp = output(&koema_comp, "eDP-1").unwrap();
    let dp = output(&koema_comp, "DP-1").unwrap();
    koema_comp.motion(2600.0, 100.0);
    koema_comp.chord(&NEW);
    assert_eq!(workspaces(&koema_comp, &edp), (2, 1));

    let off = format!("[[arrangement]]\n{DP_1}x = 0\ny = 0\n{EDP_1}enabled = false\n");
    save(&mut koema_comp, &dir, &off);
    follow(&mut koema_comp.state);
    assert_eq!(output(&koema_comp, "eDP-1"), None);
    assert_eq!(workspaces(&koema_comp, &dp), (3, 0), "as when it is unplugged");

    // a scan finds it connected, and it stays off
    let plugged = koema_comp.state.connected.clone();
    koema_comp.state.set_connected(plugged);
    follow(&mut koema_comp.state);
    assert_eq!(output(&koema_comp, "eDP-1"), None);

    // turned on again, its Áreas come back
    let on = off.replace("enabled = false", "x = 2560\ny = 0");
    save(&mut koema_comp, &dir, &on);
    follow(&mut koema_comp.state);
    let edp = output(&koema_comp, "eDP-1").unwrap();
    assert_eq!(workspaces(&koema_comp, &edp), (2, 1));
    assert_eq!(workspaces(&koema_comp, &dp), (1, 0));
    assert_eq!(geometry(&koema_comp, &edp), rect(2560, 0, 1920, 1200));
}

#[test]
fn a_monitor_is_on_in_its_fastest_mode_at_its_own_size_unless_the_gain_is_not_seen() {
    // a 200 Hz monitor that says 60 Hz is its own, as its EDID lists them
    let own_is_slow = [
        mode(2560, 1440, 60),
        mode(2560, 1440, 200),
        mode(2560, 1440, 165),
        mode(1920, 1080, 240),
    ];
    assert_eq!(fastest(&own_is_slow, 0), 1, "never a smaller size, however fast");
    let own_is_fast = [mode(1920, 1080, 60), mode(1920, 1080, 144)];
    assert_eq!(fastest(&own_is_fast, 1), 1);
    let television = [
        Mode {
            size: (3840, 2160).into(),
            refresh: 59_940,
        },
        mode(3840, 2160, 60),
    ];
    assert_eq!(fastest(&television, 0), 0);
    assert_eq!(fastest(&[], 0), 0);
}
