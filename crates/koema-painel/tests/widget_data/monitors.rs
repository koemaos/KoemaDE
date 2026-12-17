//! The Monitores page: Koema Comp's answers (as the query channel writes them) and `koema-comp.toml`
//! go in; the drawing, the lists, the snap when a monitor is dragged, the confirmation countdown
//! on a simulated clock and what the page says where it does not apply come out.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use koema_config::koema_comp::{KoemaComp, MonitorId};
use koema_painel::monitors::{Change, Monitors, Place, refresh_label, rotation_label, scale_label, scales};
use koema_painel::query;
use serde_json::Value;

use super::config_dir;

/// Koema Comp's `outputs` answer: a 4K Dell at 1.5 on the left, the laptop's panel at 1 on its
/// right, bottoms not aligned, and an HDMI monitor plugged in but off.
const OUTPUTS: &str = r#"{"version":1,"ok":[
  {"connector":"DP-1","make":"Dell Inc.","model":"DELL U2720Q","serial":"A1",
   "id":{"make":"Dell Inc.","model":"DELL U2720Q","serial":"A1"},"enabled":true,
   "modes":[{"width":3840,"height":2160,"refresh_mhz":59997,"preferred":true},
            {"width":3840,"height":2160,"refresh_mhz":30000,"preferred":false},
            {"width":1920,"height":1080,"refresh_mhz":60000,"preferred":false},
            {"width":1920,"height":1080,"refresh_mhz":59940,"preferred":false}],
   "current_mode":0,"logical":{"x":0,"y":0,"width":2560,"height":1440},"scale":1.5,
   "future_field":true},
  {"connector":"eDP-1","make":"Unknown","model":"Unknown","serial":"Unknown",
   "id":{"connector":"eDP-1"},"enabled":true,
   "modes":[{"width":1920,"height":1080,"refresh_mhz":60000,"preferred":true}],
   "current_mode":0,"logical":{"x":2560,"y":360,"width":1920,"height":1080},"scale":1.0},
  {"connector":"HDMI-A-1","make":"Unknown","model":"Unknown","serial":"Unknown",
   "id":{"connector":"HDMI-A-1"},"enabled":false,
   "modes":[{"width":1280,"height":1024,"refresh_mhz":75025,"preferred":true}],
   "current_mode":null,"logical":null,"scale":null}
]}"#;

const REAL_SESSION: &str = r#"{"version":1,"ok":{"mode":"real-session","modifier":"super"}}"#;
const WINDOW: &str = r#"{"version":1,"ok":{"mode":"window","modifier":"alt"}}"#;

/// The two halves of a Koema Comp window with `--monitors 2`.
const WINDOW_OUTPUTS: &str = r#"{"version":1,"ok":[
  {"connector":"winit-0","make":"Smithay","model":"Winit","serial":"0",
   "id":{"make":"Smithay","model":"Winit","serial":"0"},"enabled":true,
   "modes":[{"width":640,"height":720,"refresh_mhz":60000,"preferred":true}],
   "current_mode":0,"logical":{"x":0,"y":0,"width":640,"height":720},"scale":1.0},
  {"connector":"winit-1","make":"Smithay","model":"Winit","serial":"1",
   "id":{"make":"Smithay","model":"Winit","serial":"1"},"enabled":true,
   "modes":[{"width":640,"height":720,"refresh_mhz":60000,"preferred":true}],
   "current_mode":0,"logical":{"x":640,"y":0,"width":640,"height":720},"scale":1.0}
]}"#;

fn answer(line: &str) -> Option<Value> {
    query::parse(line)
}

fn real(dir: &Path) -> Monitors {
    Monitors::read(dir, answer(REAL_SESSION), answer(OUTPUTS))
}

/// Each enabled monitor's place and size, in logical pixels, as the page would write them.
fn rects(monitors: &Monitors) -> Vec<(String, i32, i32, i32, i32)> {
    monitors
        .layout
        .iter()
        .filter(|screen| screen.monitor.enabled)
        .map(|screen| {
            let (width, height) = screen.size();
            (
                screen.output.connector.clone(),
                screen.monitor.x,
                screen.monitor.y,
                width,
                height,
            )
        })
        .collect()
}

/// The arrangement Koema Comp would read from the file now, for the three monitors.
fn in_file(dir: &Path) -> Vec<(MonitorId, bool, i32, i32)> {
    let loaded = koema_config::load(dir, &KoemaComp::default());
    assert_eq!(loaded.errors, [], "the file reads clean");
    let Some(entry) = loaded.config.arrangement.first() else {
        return Vec::new();
    };
    entry
        .monitors
        .iter()
        .map(|m| (m.id.clone(), m.enabled, m.x, m.y))
        .collect()
}

fn connector(name: &str) -> MonitorId {
    MonitorId::Connector(name.into())
}

fn dell() -> MonitorId {
    MonitorId::Edid {
        make: "Dell Inc.".into(),
        model: "DELL U2720Q".into(),
        serial: "A1".into(),
    }
}

#[test]
fn without_the_file_the_monitors_are_drawn_where_koema_comp_has_them() {
    let monitors = real(&config_dir("monitors-drawn"));
    assert_eq!(monitors.place, Place::RealSession);
    assert_eq!(monitors.dimmed, None);
    assert_eq!(monitors.notice(), None);
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 2560, 1440),
            ("eDP-1".into(), 2560, 360, 1920, 1080),
        ]
    );
    // 4480 x 1440 logical pixels fit in 448 + 2 * 16 by whatever height: a tenth
    let fit = monitors.fit(480.0, 400.0);
    let drawn = monitors.drawn(&fit);
    assert_eq!(drawn.len(), 2, "the monitor that is off is not drawn");
    let dp = &drawn[0];
    assert_eq!((dp.x, dp.width, dp.height), (16.0, 256.0, 144.0));
    assert_eq!(dp.name, "Dell Inc. DELL U2720Q");
    assert_eq!(dp.resolution, "3840 × 2160");
    let edp = &drawn[1];
    assert_eq!((edp.x - dp.x, edp.y - dp.y), (256.0, 36.0), "in their real place");
    assert_eq!((edp.width, edp.height), (192.0, 108.0));
    assert_eq!(
        edp.name, "eDP-1",
        "a monitor without make, model and serial is its connector"
    );
    assert_eq!(edp.resolution, "1920 × 1080");
    // centred top to bottom
    assert_eq!(dp.y, (400.0 - 144.0) / 2.0);
    assert_eq!(monitors.hit(&fit, dp.x + 1.0, dp.y + 1.0), Some(0));
    assert_eq!(monitors.hit(&fit, edp.x + 1.0, edp.y + 1.0), Some(1));
    assert_eq!(monitors.hit(&fit, 1.0, 1.0), None);
}

#[test]
fn the_file_entry_of_the_set_plugged_in_is_what_is_drawn() {
    let dir = config_dir("monitors-file");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "\
# só o notebook
[[arrangement]]
[[arrangement.monitor]]
connector = \"eDP-1\"
scale = 2

[[arrangement]]
[[arrangement.monitor]]
make = \"Dell Inc.\"
model = \"DELL U2720Q\"
serial = \"A1\"
y = 1080
scale = 2

[[arrangement.monitor]]
connector = \"eDP-1\"

[[arrangement.monitor]]
connector = \"HDMI-A-1\"
enabled = false
",
    )
    .unwrap();
    let monitors = real(&dir);
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 1080, 1920, 1080),
            // automatic, which Koema Comp says is 1 for this mode
            ("eDP-1".into(), 0, 0, 1920, 1080),
        ]
    );
}

#[test]
fn the_lists_offer_only_what_the_monitor_offers() {
    let monitors = real(&config_dir("monitors-lists"));
    let dell = &monitors.layout[0];
    assert_eq!(dell.resolutions(), [(3840, 2160), (1920, 1080)]);
    assert_eq!(dell.mode(), (3840, 2160, 59997));
    assert_eq!(dell.refresh_rates(), [59997, 30000], "at the resolution chosen");
    let labels: Vec<String> = dell.refresh_rates().into_iter().map(refresh_label).collect();
    assert_eq!(labels, ["59,997 Hz", "30 Hz"]);
    assert_eq!(refresh_label(59940), "59,94 Hz");
    assert_eq!(monitors.layout[1].resolutions(), [(1920, 1080)]);
    assert_eq!(monitors.layout[2].resolutions(), [(1280, 1024)]);
    assert_eq!(monitors.layout[2].refresh_rates(), [75025]);

    let all: Vec<String> = scales().into_iter().map(scale_label).collect();
    assert_eq!(
        all,
        [
            "Automática",
            "1×",
            "1,25×",
            "1,5×",
            "1,75×",
            "2×",
            "2,25×",
            "2,5×",
            "2,75×",
            "3×"
        ]
    );
    assert_eq!(dell.monitor.scale, None, "no file: automatic");
}

#[test]
fn a_new_resolution_takes_a_refresh_rate_it_offers_and_the_neighbour_follows_the_new_size() {
    let dir = config_dir("monitors-resolution");
    let mut monitors = real(&dir);
    let now = Instant::now();
    monitors
        .change(
            Change::Resolution {
                monitor: 0,
                width: 1920,
                height: 1080,
            },
            now,
        )
        .unwrap();
    let screen = &monitors.layout[0];
    assert_eq!(
        screen.mode(),
        (1920, 1080, 60000),
        "59.997 Hz is not offered there: the first"
    );
    assert_eq!(screen.refresh_rates(), [60000, 59940]);
    // the automatic scale of a new mode is not known: as 1, the largest it can be
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 1920, 1080),
            ("eDP-1".into(), 1920, 360, 1920, 1080)
        ]
    );
    assert_eq!(
        in_file(&dir),
        [
            (dell(), true, 0, 0),
            (connector("eDP-1"), true, 1920, 360),
            (connector("HDMI-A-1"), false, 0, 0),
        ]
    );
    monitors
        .change(
            Change::Refresh {
                monitor: 0,
                mhz: 59940,
            },
            now,
        )
        .unwrap();
    assert_eq!(monitors.layout[0].mode(), (1920, 1080, 59940));
}

#[test]
fn dragging_a_monitor_snaps_it_edge_to_edge_without_overlap_or_gap() {
    let mut monitors = real(&config_dir("monitors-snap"));
    // dropped over the Dell's right half: pushed out to its nearest edge, the right one
    assert_eq!(monitors.snap(1, 2000, 200), Some((2560, 200)));
    // dropped far away to the right: brought back against the Dell
    assert_eq!(monitors.snap(1, 9000, 100), Some((2560, 100)));
    // near the Dell's top: its top edge
    assert_eq!(monitors.snap(1, 2600, 40), Some((2560, 0)));
    // near its bottom-right: bottoms aligned
    assert_eq!(monitors.snap(1, 2700, 400), Some((2560, 360)));
    // dropped below the Dell, a little in: under it
    assert_eq!(monitors.snap(1, 500, 1500), Some((500, 1440)));
    // only a corner touching is a gap: slid along until an edge is shared
    let (x, y) = monitors.snap(1, 2560, 1440).unwrap();
    assert!(x < 2560 || y < 1440, "{x},{y}");
    // above the Dell, to the left
    assert_eq!(monitors.snap(1, -1000, -1000), Some((-1000, -1080)));

    monitors
        .change(
            Change::Place {
                monitor: 1,
                x: 300,
                y: 1500,
            },
            Instant::now(),
        )
        .unwrap();
    // moved as a whole so that the leftmost and topmost are at 0
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 2560, 1440),
            ("eDP-1".into(), 300, 1440, 1920, 1080)
        ]
    );
}

#[test]
fn of_three_monitors_the_one_dragged_never_leaves_the_other_two_apart() {
    let dir = config_dir("monitors-three");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "\
[[arrangement]]
[[arrangement.monitor]]
make = \"Dell Inc.\"
model = \"DELL U2720Q\"
serial = \"A1\"
scale = 2
[[arrangement.monitor]]
connector = \"eDP-1\"
x = 1920
scale = 1
[[arrangement.monitor]]
connector = \"HDMI-A-1\"
x = 3840
scale = 1
",
    )
    .unwrap();
    let mut monitors = real(&dir);
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 1920, 1080),
            ("eDP-1".into(), 1920, 0, 1920, 1080),
            ("HDMI-A-1".into(), 3840, 0, 1280, 1024),
        ]
    );
    // the middle one dragged below the left one would leave a gap between the other two: it
    // stays between them, as low as it can still touch both
    assert_eq!(monitors.snap(1, 0, 1080), Some((1920, 1023)));
    // the one on the right goes under the left one
    assert_eq!(monitors.snap(2, 300, 1100), Some((300, 1080)));

    // turning the middle one off: the right one comes against the left one
    monitors
        .change(
            Change::Enabled {
                monitor: 1,
                on: false,
            },
            Instant::now(),
        )
        .unwrap();
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 1920, 1080),
            ("HDMI-A-1".into(), 1920, 0, 1280, 1024)
        ]
    );
    // and on again: to the right of the rightmost
    monitors
        .change(Change::Enabled { monitor: 1, on: true }, Instant::now())
        .unwrap();
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 1920, 1080),
            ("eDP-1".into(), 3200, 0, 1920, 1080),
            ("HDMI-A-1".into(), 1920, 0, 1280, 1024),
        ]
    );
}

#[test]
fn a_larger_scale_brings_the_neighbour_against_the_smaller_monitor() {
    let dir = config_dir("monitors-scale");
    let mut monitors = real(&dir);
    monitors
        .change(
            Change::Scale {
                monitor: 0,
                scale: Some(2.0),
            },
            Instant::now(),
        )
        .unwrap();
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 1920, 1080),
            ("eDP-1".into(), 1920, 360, 1920, 1080)
        ]
    );
    assert_eq!(
        monitors.seconds_left(Instant::now()),
        None,
        "a scale needs no confirmation"
    );
    let loaded = koema_config::load(&dir, &KoemaComp::default());
    assert_eq!(loaded.config.arrangement[0].monitors[0].scale, Some(2.0));
}

#[test]
fn an_automatic_scale_is_taken_from_koema_comp_only_once_it_had_time_to_apply_it() {
    let dir = config_dir("monitors-automatic");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "\
[[arrangement]]
[[arrangement.monitor]]
make = \"Dell Inc.\"
model = \"DELL U2720Q\"
serial = \"A1\"
scale = 1.5
[[arrangement.monitor]]
connector = \"eDP-1\"
x = 2560
y = 360
[[arrangement.monitor]]
connector = \"HDMI-A-1\"
enabled = false
",
    )
    .unwrap();
    let mut monitors = real(&dir);
    let now = Instant::now();
    monitors
        .change(
            Change::Scale {
                monitor: 0,
                scale: None,
            },
            now,
        )
        .unwrap();
    // 1.5 is the scale chosen, not the automatic one: as 1 until Koema Comp says
    let automatic_unknown = [
        ("DP-1".into(), 0, 0, 3840, 2160),
        ("eDP-1".into(), 3840, 360, 1920, 1080),
    ];
    assert_eq!(rects(&monitors), automatic_unknown);
    // asked again before Koema Comp read the file: its answer still has the 1.5 chosen
    monitors.answered(answer(REAL_SESSION), answer(OUTPUTS));
    assert_eq!(rects(&monitors), automatic_unknown);
    // asked again later: Koema Comp's automatic scale for the Dell is 2
    let applied = OUTPUTS
        .replace("\"scale\":1.5", "\"scale\":2.0")
        .replace("\"width\":2560,\"height\":1440", "\"width\":1920,\"height\":1080");
    monitors.answered(answer(REAL_SESSION), answer(&applied));
    assert_eq!(rects(&monitors)[0], ("DP-1".into(), 0, 0, 1920, 1080));
    // the next change brings the laptop against it
    monitors
        .change(
            Change::Refresh {
                monitor: 0,
                mhz: 30000,
            },
            now,
        )
        .unwrap();
    assert_eq!(
        rects(&monitors),
        [
            ("DP-1".into(), 0, 0, 1920, 1080),
            ("eDP-1".into(), 1920, 360, 1920, 1080)
        ]
    );
}

#[test]
fn the_last_monitor_on_cannot_be_turned_off() {
    let dir = config_dir("monitors-last");
    let mut monitors = real(&dir);
    assert_eq!(monitors.can_turn_off(0), Ok(()));
    monitors
        .change(
            Change::Enabled {
                monitor: 0,
                on: false,
            },
            Instant::now(),
        )
        .unwrap();
    assert_eq!(
        monitors.can_turn_off(1),
        Err("É o único monitor ligado.".to_owned())
    );
    let before = std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap();
    monitors
        .change(
            Change::Enabled {
                monitor: 1,
                on: false,
            },
            Instant::now(),
        )
        .unwrap();
    assert!(monitors.layout[1].monitor.enabled);
    assert_eq!(
        std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap(),
        before
    );
}

#[test]
fn a_change_of_mode_or_place_counts_down_15_seconds_and_without_confirmation_goes_back() {
    let dir = config_dir("monitors-countdown");
    let file = dir.join("koema-comp.toml");
    let mine = "# o meu arquivo\n[keyboard]\nrepeat_delay = 300\n";
    std::fs::write(&file, mine).unwrap();
    let mut monitors = real(&dir);
    let start = Instant::now();
    let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
    assert_eq!(monitors.seconds_left(start), None);

    monitors
        .change(
            Change::Resolution {
                monitor: 0,
                width: 1920,
                height: 1080,
            },
            at(0.0),
        )
        .unwrap();
    assert_eq!(monitors.layout[0].mode(), (1920, 1080, 60000), "written at once");
    assert_eq!(monitors.seconds_left(at(0.0)), Some(15));
    assert_eq!(monitors.seconds_left(at(0.5)), Some(15));
    assert_eq!(monitors.seconds_left(at(14.2)), Some(1));
    assert!(!monitors.tick(at(14.9)).unwrap());
    // a second change while it counts: back to 15, and back to the arrangement before both
    monitors
        .change(
            Change::Place {
                monitor: 1,
                x: 0,
                y: 2000,
            },
            at(10.0),
        )
        .unwrap();
    assert_eq!(monitors.seconds_left(at(10.0)), Some(15));
    // Koema Comp asked again while it counts: it still counts
    monitors.answered(answer(REAL_SESSION), answer(OUTPUTS));
    assert_eq!(monitors.seconds_left(at(11.0)), Some(14));
    assert!(!monitors.tick(at(24.9)).unwrap());
    assert!(
        monitors.tick(at(25.0)).unwrap(),
        "15 seconds without confirmation"
    );
    assert_eq!(monitors.seconds_left(at(25.0)), None);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        mine,
        "the file as it was"
    );
    assert_eq!(monitors.layout[0].mode(), (3840, 2160, 59997));
    assert_eq!(rects(&monitors)[1], ("eDP-1".into(), 2560, 360, 1920, 1080));
}

#[test]
fn confirming_keeps_the_change() {
    let dir = config_dir("monitors-keep");
    let mut monitors = real(&dir);
    let start = Instant::now();
    monitors
        .change(
            Change::Refresh {
                monitor: 0,
                mhz: 30000,
            },
            start,
        )
        .unwrap();
    monitors.keep();
    assert_eq!(monitors.seconds_left(start), None);
    assert!(!monitors.tick(start + Duration::from_secs(60)).unwrap());
    assert_eq!(monitors.layout[0].mode(), (3840, 2160, 30000));
    assert_eq!(in_file(&dir).len(), 3);
}

#[test]
fn closing_the_painel_while_it_counts_writes_the_arrangement_before_back() {
    let dir = config_dir("monitors-close");
    let file = dir.join("koema-comp.toml");
    let before = "\
[[arrangement]]
# o notebook à direita
[[arrangement.monitor]]
make = \"Dell Inc.\"
model = \"DELL U2720Q\"
serial = \"A1\"
[[arrangement.monitor]]
connector = \"eDP-1\"
x = 2560
y = 360
[[arrangement.monitor]]
connector = \"HDMI-A-1\"
enabled = false
";
    std::fs::write(&file, before).unwrap();
    let mut monitors = real(&dir);
    monitors
        .change(Change::Enabled { monitor: 2, on: true }, Instant::now())
        .unwrap();
    assert!(
        monitors.seconds_left(Instant::now()).is_some(),
        "turning on asks too"
    );
    monitors.undo().unwrap();
    assert_eq!(monitors.seconds_left(Instant::now()), None);
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(koema_config::load(&dir, &KoemaComp::default()).errors, []);
    assert!(after.contains("enabled = false"), "{after}");
    assert!(after.contains("x = 2560"), "{after}");
    // nothing pending: closing writes nothing
    monitors.undo().unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
}

#[test]
fn in_the_window_mode_only_the_scale_changes_and_the_page_says_why() {
    let dir = config_dir("monitors-window");
    let mut monitors = Monitors::read(&dir, answer(WINDOW), answer(WINDOW_OUTPUTS));
    assert_eq!(monitors.place, Place::Window);
    assert_eq!(monitors.dimmed, None);
    assert_eq!(
        monitors.notice().as_deref(),
        Some(
            "No modo janela os monitores são partes da janela: aqui só a escala vale. \
             Resolução, taxa de atualização, posição e desligar valem na sessão real."
        )
    );
    assert!(monitors.fixed());
    // each line the window mode fixes says so itself, and not the reason of another
    let why = monitors.lists_why(0);
    assert_eq!(why.as_deref(), Some("No modo janela só a escala vale."));
    assert_eq!(monitors.fixed_why(), why);
    assert_eq!(rects(&monitors).len(), 2);
    let now = Instant::now();
    monitors
        .change(
            Change::Place {
                monitor: 1,
                x: 0,
                y: 720,
            },
            now,
        )
        .unwrap();
    monitors
        .change(
            Change::Enabled {
                monitor: 1,
                on: false,
            },
            now,
        )
        .unwrap();
    assert!(
        !dir.join("koema-comp.toml").exists(),
        "nothing but the scale is written"
    );
    monitors
        .change(
            Change::Scale {
                monitor: 0,
                scale: Some(2.0),
            },
            now,
        )
        .unwrap();
    assert_eq!(monitors.seconds_left(now), None);
    let arrangement = koema_config::load(&dir, &KoemaComp::default()).config.arrangement;
    let scales: Vec<_> = arrangement[0].monitors.iter().map(|m| m.scale).collect();
    assert_eq!(scales, [Some(2.0), None]);
}

#[test]
fn a_question_on_the_channel_gets_its_result_and_an_error_gets_none() {
    use std::io::{BufRead, BufReader, Write};
    let socket = config_dir("monitors-channel").join("koema-comp.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let koema_comp = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for answer in [REAL_SESSION, r#"{"version":1,"error":"unknown query \"nope\""}"#] {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            asked.push(line);
            writeln!(&stream, "{answer}").unwrap();
        }
        asked
    });
    assert_eq!(
        query::ask_at(&socket, "session"),
        Some(serde_json::json!({"mode": "real-session", "modifier": "super"}))
    );
    assert_eq!(query::ask_at(&socket, "nope"), None);
    assert_eq!(
        koema_comp.join().unwrap(),
        ["{\"query\":\"session\"}\n", "{\"query\":\"nope\"}\n"]
    );
    assert_eq!(query::parse(r#"{"version":2,"ok":{}}"#), None, "another version");
    assert_eq!(query::ask_at(&socket, "session"), None, "nobody there");
}

#[test]
fn outside_koema_comp_the_page_says_it_only_applies_inside() {
    let monitors = Monitors::read(&config_dir("monitors-outside"), None, None);
    assert_eq!(monitors.place, Place::Outside);
    assert!(monitors.layout.is_empty());
    let dimmed = monitors.dimmed.unwrap();
    assert_eq!(
        dimmed.why,
        "Fora do Koema Comp o Painel de Configurações não sabe quais monitores há: \
         esta página só vale dentro dele."
    );
    assert_eq!(dimmed.leads_to, None);
}

#[test]
fn an_arrangement_in_error_in_the_file_is_never_overwritten() {
    let dir = config_dir("monitors-error");
    let file = dir.join("koema-comp.toml");
    let broken = "\
[[arrangement]]
[[arrangement.monitor]]
connector = \"eDP-1\"
scael = 2
";
    std::fs::write(&file, broken).unwrap();
    let mut monitors = real(&dir);
    let dimmed = monitors.dimmed.clone().unwrap();
    assert!(
        dimmed.why.starts_with("O arranjo no arquivo tem um erro"),
        "{}",
        dimmed.why
    );
    assert_eq!(dimmed.leads_to, Some(koema_painel::Lead::File(file.clone())));
    monitors
        .change(
            Change::Scale {
                monitor: 0,
                scale: Some(2.0),
            },
            Instant::now(),
        )
        .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

/// Review, item 16 (story 7): a monitor that is off says why its lists cannot be changed.
#[test]
fn an_off_monitor_says_why_its_lists_are_greyed() {
    let monitors = real(&config_dir("monitors-off-why"));
    let why = monitors.lists_why(2).expect("the HDMI monitor is off");
    assert!(why.contains("Ligue"), "{why}");
    assert_eq!(monitors.lists_why(0), None);
}

#[test]
fn a_rotation_is_written_turns_the_drawing_and_goes_back_without_confirmation() {
    let dir = config_dir("monitors-rotation");
    let file = dir.join("koema-comp.toml");
    let mut monitors = real(&dir);
    let start = Instant::now();
    // the Dell at 1.5 shows 2560 x 1440; the laptop's panel is at its right
    assert_eq!(rects(&monitors)[0], ("DP-1".into(), 0, 0, 2560, 1440));
    monitors
        .change(
            Change::Rotation {
                monitor: 0,
                rotation: 90,
            },
            start,
        )
        .unwrap();
    // 1440 wide and 2560 tall, and the neighbour is no longer overlapped or apart from it
    assert_eq!(monitors.layout[0].monitor.rotation, 90);
    assert_eq!(rects(&monitors)[0], ("DP-1".into(), 0, 0, 1440, 2560));
    assert_eq!(rects(&monitors)[1].1, 1440);
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("rotation = 90"), "{written}");
    let loaded = koema_config::load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, []);
    assert_eq!(loaded.config.arrangement[0].monitors[0].rotation, 90);
    assert_eq!(loaded.config.arrangement[0].monitors[1].rotation, 0);
    // the drawing has the turned proportions: taller than wide
    let fit = monitors.fit(400.0, 300.0);
    let drawn = &monitors.drawn(&fit)[0];
    assert!(drawn.height > drawn.width, "{drawn:?}");
    assert_eq!(drawn.resolution, "2160 × 3840");
    assert_eq!(monitors.seconds_left(start), Some(15));

    // read again, as when the page is opened later
    let again = real(&dir);
    assert_eq!(again.layout[0].monitor.rotation, 90);
    assert_eq!(rotation_label(0), "Normal");
    assert_eq!(rotation_label(270), "270°");

    // no answer: the file is as it was
    assert!(monitors.tick(start + Duration::from_secs(15)).unwrap());
    assert_eq!(monitors.layout[0].monitor.rotation, 0);
    assert_eq!(rects(&monitors)[0], ("DP-1".into(), 0, 0, 2560, 1440));
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap_or_default()
            .contains("rotation = 90")
    );

    // confirmed: it stays
    monitors
        .change(
            Change::Rotation {
                monitor: 0,
                rotation: 180,
            },
            start,
        )
        .unwrap();
    monitors.keep();
    assert!(!monitors.tick(start + Duration::from_secs(60)).unwrap());
    assert_eq!(monitors.layout[0].monitor.rotation, 180);
    assert_eq!(rects(&monitors)[0], ("DP-1".into(), 0, 0, 2560, 1440));
}

#[test]
fn in_the_window_mode_the_rotation_is_not_changed() {
    let dir = config_dir("monitors-rotation-window");
    let mut monitors = Monitors::read(&dir, answer(WINDOW), answer(WINDOW_OUTPUTS));
    monitors
        .change(
            Change::Rotation {
                monitor: 0,
                rotation: 90,
            },
            Instant::now(),
        )
        .unwrap();
    assert_eq!(monitors.layout[0].monitor.rotation, 0);
    assert!(!dir.join("koema-comp.toml").exists());
}

/// The mirror is drawn inside its source at the share of it the page always gave it (four fifths),
/// and its top edge goes under the two lines of the source's own text (its name and its
/// resolution), so that the rectangle never crosses them, at any size of the drawing.
#[test]
fn the_mirror_leaves_the_text_of_its_source_readable() {
    let dir = config_dir("monitors-mirror-text");
    let mut monitors = real(&dir);
    monitors
        .change(
            Change::Mirror {
                monitor: 1,
                of: Some(0),
            },
            Instant::now(),
        )
        .unwrap();
    for (width, height) in [(480.0, 400.0), (300.0, 220.0)] {
        let fit = monitors.fit(width, height);
        let drawn = monitors.drawn(&fit);
        let (source, mirror) = (&drawn[0], &drawn[1]);
        assert!(mirror.mirror && !source.mirror);
        assert!(
            mirror.y >= source.y + koema_painel::monitors::LABEL_HEIGHT,
            "the top edge under the source's text, in a drawing {width} x {height}: {source:?} {mirror:?}"
        );
        assert!(
            mirror.x > source.x
                && mirror.x + mirror.width < source.x + source.width
                && mirror.y + mirror.height < source.y + source.height
                && mirror.height > 0.0,
            "{source:?} {mirror:?}"
        );
        // as wide as before, four fifths of the source
        assert!(
            (mirror.width - source.width * 0.8).abs() < 1e-9,
            "{source:?} {mirror:?}"
        );
    }
}

#[test]
fn a_mirror_is_written_drawn_over_its_source_without_place_or_scale_and_goes_back() {
    let dir = config_dir("monitors-mirror");
    let file = dir.join("koema-comp.toml");
    let mut monitors = real(&dir);
    let start = Instant::now();
    assert_eq!(
        monitors.mirror_choices(1),
        [0],
        "the monitor on and not a mirror; the off one is not"
    );
    assert_eq!(
        monitors.mirror_choices(2),
        Vec::<usize>::new(),
        "an off monitor mirrors nothing"
    );

    // an off monitor cannot be mirrored, nor a monitor itself
    for of in [Some(2), Some(1)] {
        monitors.change(Change::Mirror { monitor: 1, of }, start).unwrap();
        assert_eq!(monitors.mirrored(1), None);
    }
    assert!(!file.exists());

    monitors
        .change(
            Change::Mirror {
                monitor: 1,
                of: Some(0),
            },
            start,
        )
        .unwrap();
    assert_eq!(monitors.mirrored(1), Some(0));
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("mirror = "), "{written}");
    let loaded = koema_config::load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, []);
    assert_eq!(loaded.config.arrangement[0].monitors[1].mirror, Some(dell()));
    assert_eq!(
        monitors.seconds_left(start),
        Some(15),
        "asks to keep it, as any change"
    );

    // the mirror has no place in the arrangement: the Dell is alone in it
    assert_eq!(monitors.can_turn_off(0).unwrap_err(), "É o único monitor ligado.");
    let fit = monitors.fit(480.0, 400.0);
    let drawn = monitors.drawn(&fit);
    assert_eq!(drawn.len(), 2);
    let (source, mirror) = (&drawn[0], &drawn[1]);
    assert!(!source.mirror && mirror.mirror);
    assert_eq!(mirror.monitor, 1);
    assert_eq!(mirror.resolution, "espelho de Dell Inc. DELL U2720Q");
    assert!(
        mirror.x > source.x
            && mirror.y > source.y
            && mirror.x + mirror.width < source.x + source.width
            && mirror.y + mirror.height < source.y + source.height,
        "{source:?} {mirror:?}"
    );
    // clicking it picks the source: a mirror is not dragged
    assert_eq!(
        monitors.hit(
            &fit,
            mirror.x + mirror.width / 2.0,
            mirror.y + mirror.height / 2.0
        ),
        Some(0)
    );
    // no choice of place or scale
    let before = monitors.layout[1].monitor.clone();
    monitors
        .change(
            Change::Place {
                monitor: 1,
                x: 5000,
                y: 0,
            },
            start,
        )
        .unwrap();
    monitors
        .change(
            Change::Scale {
                monitor: 1,
                scale: Some(2.0),
            },
            start,
        )
        .unwrap();
    assert_eq!(monitors.layout[1].monitor, before);
    let why = monitors.lists_why(1).expect("a mirror says why");
    assert!(why.contains("Espelho de Dell Inc. DELL U2720Q"), "{why}");
    // the source cannot itself be a mirror
    assert_eq!(monitors.mirror_choices(0), Vec::<usize>::new());

    // no answer: the file is as it was
    assert!(monitors.tick(start + Duration::from_secs(15)).unwrap());
    assert_eq!(monitors.mirrored(1), None);
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap_or_default()
            .contains("mirror")
    );

    // kept, then taken off: the monitor is back in the arrangement, touching the other
    monitors
        .change(
            Change::Mirror {
                monitor: 1,
                of: Some(0),
            },
            start,
        )
        .unwrap();
    monitors.keep();
    monitors
        .change(Change::Mirror { monitor: 1, of: None }, start)
        .unwrap();
    assert_eq!(monitors.mirrored(1), None);
    assert_eq!(rects(&monitors).len(), 2);
    let (a, b) = (&rects(&monitors)[0], &rects(&monitors)[1]);
    assert!(
        a.1 + a.3 == b.1 || b.1 + b.3 == a.1 || a.2 + a.4 == b.2 || b.2 + b.4 == a.2,
        "touching"
    );
    assert!(!std::fs::read_to_string(&file).unwrap().contains("mirror"));

    // turning off the monitor that is shown takes the mirror off it
    monitors.keep();
    monitors
        .change(
            Change::Mirror {
                monitor: 2,
                of: Some(0),
            },
            start,
        )
        .unwrap();
    assert_eq!(monitors.mirrored(2), None, "it is off");
    monitors
        .change(Change::Enabled { monitor: 2, on: true }, start)
        .unwrap();
    monitors
        .change(
            Change::Mirror {
                monitor: 2,
                of: Some(0),
            },
            start,
        )
        .unwrap();
    assert_eq!(monitors.mirrored(2), Some(0));
    monitors
        .change(
            Change::Enabled {
                monitor: 0,
                on: false,
            },
            start,
        )
        .unwrap();
    assert_eq!(monitors.mirrored(2), None);
    assert!(!monitors.layout[0].monitor.enabled);
}

#[test]
fn in_the_window_mode_a_mirror_is_not_chosen() {
    let dir = config_dir("monitors-mirror-window");
    let mut monitors = Monitors::read(&dir, answer(WINDOW), answer(WINDOW_OUTPUTS));
    monitors
        .change(
            Change::Mirror {
                monitor: 1,
                of: Some(0),
            },
            Instant::now(),
        )
        .unwrap();
    assert_eq!(monitors.mirrored(1), None);
    assert!(!dir.join("koema-comp.toml").exists());
}
