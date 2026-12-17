//! "Configuração e Temas", the arrangement of monitors in `koema-comp.toml`: one entry per set of
//! monitors, each checked on its own and an error on its own line.

use std::path::{Path, PathBuf};

use koema_config::{
    FileError,
    koema_comp::{Arrangement, KoemaComp, Mode, Monitor, MonitorId},
    load, set,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("arrangement-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn edid(serial: &str) -> MonitorId {
    MonitorId::Edid {
        make: "Dell Inc.".into(),
        model: "DELL U2720Q".into(),
        serial: serial.into(),
    }
}

fn monitor(id: MonitorId, x: i32, y: i32) -> Monitor {
    Monitor {
        id,
        enabled: true,
        x,
        y,
        mode: None,
        scale: None,
        rotation: 0,
        mirror: None,
    }
}

const TWO_SETS: &str = r#"[keyboard]
repeat_rate = 30

# at the desk
[[arrangement]]

[[arrangement.monitor]]
make = "Dell Inc."
model = "DELL U2720Q"
serial = "A1"
x = 0
y = 0
width = 3840
height = 2160
refresh = 59.997
scale = 1.5

[[arrangement.monitor]]
connector = "eDP-1"
x = 640
y = 1440
scale = "auto"

# the laptop alone
[[arrangement]]

[[arrangement.monitor]]
connector = "eDP-1"
scale = 2
"#;

#[test]
fn each_set_of_monitors_has_its_own_arrangement() {
    let dir = config_dir("two-sets");
    std::fs::write(dir.join("koema-comp.toml"), TWO_SETS).unwrap();
    let loaded = load::<KoemaComp>(&dir, &KoemaComp::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    let desk = Arrangement {
        line: Some(5),
        monitors: vec![
            Monitor {
                mode: Some(Mode {
                    width: 3840,
                    height: 2160,
                    refresh: Some(59_997),
                }),
                scale: Some(1.5),
                ..monitor(edid("A1"), 0, 0)
            },
            monitor(MonitorId::Connector("eDP-1".into()), 640, 1440),
        ],
    };
    let alone = Arrangement {
        line: Some(25),
        monitors: vec![Monitor {
            scale: Some(2.0),
            ..monitor(MonitorId::Connector("eDP-1".into()), 0, 0)
        }],
    };
    assert_eq!(loaded.config.arrangement, vec![desk.clone(), alone.clone()]);
    assert_eq!(loaded.config.keyboard.repeat_rate, 30);

    // the set is the same whatever the order its monitors are named in
    let config = loaded.config;
    let desk_ids = [MonitorId::Connector("eDP-1".into()), edid("A1")];
    assert_eq!(config.arrangement_of(&desk_ids), Some(&desk));
    assert_eq!(config.arrangement_of(&desk_ids[..1]), Some(&alone));
    assert_eq!(config.arrangement_of(&[edid("A1")]), None);
}

#[test]
fn entries_added_under_the_examples_empty_arrangement_are_read() {
    // a user copies the example file and adds entries under it
    let dir = config_dir("from-example");
    let entries = &TWO_SETS[TWO_SETS.find("# at the desk").unwrap()..];
    let text = format!("{}\n{entries}", koema_config::example::<KoemaComp>());
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    let loaded = load::<KoemaComp>(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.arrangement.len(), 2);
}

#[test]
fn a_monitor_is_known_by_make_model_and_serial_or_else_by_its_connector() {
    assert_eq!(
        MonitorId::new("DP-1", "Dell Inc.", "DELL U2720Q", "A1"),
        edid("A1")
    );
    // the real session writes "Unknown" for what the EDID does not give
    for (make, model, serial) in [
        ("Unknown", "DELL U2720Q", "A1"),
        ("Dell Inc.", "", "A1"),
        ("Dell Inc.", "DELL U2720Q", "Unknown"),
    ] {
        assert_eq!(
            MonitorId::new("eDP-1", make, model, serial),
            MonitorId::Connector("eDP-1".into())
        );
    }
}

#[test]
fn an_invalid_entry_is_an_error_on_its_own_line_and_the_arrangement_in_force_stays() {
    let dir = config_dir("invalid");
    let in_force = KoemaComp {
        arrangement: vec![Arrangement {
            line: None,
            monitors: vec![monitor(edid("old"), 0, 0)],
        }],
        ..KoemaComp::default()
    };
    let text = r#"[keyboard]
repeat_rate = 30

[[arrangement]]
[[arrangement.monitor]]
connector = "DP-1"

[[arrangement]]
[[arrangement.monitor]]
connector = "DP-2"
[[arrangement.monitor]]
connector = "HDMI-A-1"
scale = 7

[[arrangement]]
[[arrangement.monitor]]
connector = "DP-3"
enabled = false

[[arrangement]]
[[arrangement.monitor]]
make = "Dell Inc."
connector = "DP-4"

[[arrangement]]
[[arrangement.monitor]]
connector = "DP-1"
"#;
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    let loaded = load::<KoemaComp>(&dir, &in_force);
    let error = |line, reason: &str| FileError {
        file: dir.join("koema-comp.toml"),
        line: Some(line),
        reason: format!("arrangement: {reason}"),
    };
    assert_eq!(
        loaded.errors,
        vec![
            error(11, "scale: precisa ser \"auto\" ou de 1 a 3 em passos de 0,25"),
            error(15, "todos os monitores do conjunto estão desligados"),
            error(21, "um monitor tem make, model e serial, ou então só connector"),
            error(25, "este conjunto de monitores já tem um arranjo"),
        ]
    );
    // the other keys still apply
    assert_eq!(loaded.config.keyboard.repeat_rate, 30);
    assert_eq!(loaded.config.arrangement, in_force.arrangement);

    // not a list of tables: the key's error, and the arrangement in force stays
    std::fs::write(dir.join("koema-comp.toml"), "arrangement = 3\n").unwrap();
    let loaded = load::<KoemaComp>(&dir, &in_force);
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.errors[0].line, Some(1));
    assert_eq!(loaded.config.arrangement, in_force.arrangement);
}

/// The arrangements of `config` as written in a file, where they have no line.
fn without_lines(config: &KoemaComp) -> Vec<Arrangement> {
    let mut arrangement = config.arrangement.clone();
    for set in &mut arrangement {
        set.line = None;
    }
    arrangement
}

fn read_back(file: &Path) -> KoemaComp {
    let loaded = load::<KoemaComp>(file.parent().unwrap(), &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    loaded.config
}

#[test]
fn the_arrangement_written_as_the_painel_does_reads_back_the_same() {
    let dir = config_dir("written");
    let file = dir.join("koema-comp.toml");
    std::fs::write(&file, TWO_SETS).unwrap();
    let mut config = read_back(&file);
    // the Painel turns the laptop's screen off at the desk and writes the whole arrangement
    config.arrangement[0].monitors[1].enabled = false;
    let key = koema_config::Model::KEYS
        .iter()
        .find(|key: &&koema_config::Key<KoemaComp>| key.path == ["arrangement"])
        .unwrap();
    set(&file, &["arrangement"], Some((key.get)(&config))).unwrap();
    let written = read_back(&file);
    assert_eq!(without_lines(&written), without_lines(&config));
    assert_eq!(written.keyboard.repeat_rate, 30);
}

#[test]
fn a_monitors_rotation_is_a_quarter_turn_and_reads_back_as_written() {
    let dir = config_dir("rotation");
    let file = dir.join("koema-comp.toml");
    let entry = |rotation: &str| {
        format!("[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"DP-1\"\n{rotation}\n")
    };
    for (text, degrees) in [
        ("", 0),
        ("rotation = 90", 90),
        ("rotation = 180", 180),
        ("rotation = 270", 270),
    ] {
        std::fs::write(&file, entry(text)).unwrap();
        let mut config = read_back(&file);
        assert_eq!(config.arrangement[0].monitors[0].rotation, degrees, "{text:?}");
        // written whole, as the Painel does
        config.arrangement[0].monitors[0].rotation = 90;
        let key = koema_config::Model::KEYS
            .iter()
            .find(|key: &&koema_config::Key<KoemaComp>| key.path == ["arrangement"])
            .unwrap();
        set(&file, &["arrangement"], Some((key.get)(&config))).unwrap();
        assert_eq!(read_back(&file).arrangement[0].monitors[0].rotation, 90);
    }
    for bad in [
        "rotation = 45",
        "rotation = -90",
        "rotation = 360",
        "rotation = \"90\"",
        "rotation = 90.0",
    ] {
        std::fs::write(&file, entry(bad)).unwrap();
        let loaded = load::<KoemaComp>(&dir, &KoemaComp::default());
        assert_eq!(loaded.errors.len(), 1, "{bad}");
        assert!(
            loaded.errors[0]
                .reason
                .contains("rotation: precisa ser 0, 90, 180 ou 270"),
            "{bad}"
        );
        assert_eq!(loaded.config.arrangement, vec![], "{bad}");
    }
    assert_eq!(koema_config::koema_comp::turned((1920, 1080), 90), (1080, 1920));
    assert_eq!(koema_config::koema_comp::turned((1920, 1080), 180), (1920, 1080));
}

#[test]
fn a_monitor_mirrors_another_by_connector_or_by_make_model_and_serial() {
    let dir = config_dir("mirror");
    let file = dir.join("koema-comp.toml");
    let set_of = |second: &str| {
        format!(
            "[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"DP-1\"\n\
             [[arrangement.monitor]]\nconnector = \"HDMI-A-1\"\n{second}\n"
        )
    };
    let key = koema_config::Model::KEYS
        .iter()
        .find(|key: &&koema_config::Key<KoemaComp>| key.path == ["arrangement"])
        .unwrap();
    std::fs::write(&file, set_of("")).unwrap();
    assert_eq!(read_back(&file).arrangement[0].monitors[1].mirror, None);

    for text in ["mirror = \"DP-1\"", "mirror = { connector = \"DP-1\" }"] {
        std::fs::write(&file, set_of(text)).unwrap();
        let mut config = read_back(&file);
        let source = Some(MonitorId::Connector("DP-1".into()));
        assert_eq!(config.arrangement[0].monitors[1].mirror, source, "{text}");
        // written whole, as the Painel does
        set(&file, &["arrangement"], Some((key.get)(&config))).unwrap();
        assert_eq!(read_back(&file).arrangement[0].monitors[1].mirror, source);
        config.arrangement[0].monitors[1].mirror = None;
        set(&file, &["arrangement"], Some((key.get)(&config))).unwrap();
        assert_eq!(read_back(&file).arrangement[0].monitors[1].mirror, None);
    }

    // by EDID, and written back the same way
    let text = "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Dell Inc.\"\nmodel = \"DELL U2720Q\"\nserial = \"A\"\n\
                [[arrangement.monitor]]\nconnector = \"HDMI-A-1\"\n\
                mirror = { make = \"Dell Inc.\", model = \"DELL U2720Q\", serial = \"A\" }\n";
    std::fs::write(&file, text).unwrap();
    let config = read_back(&file);
    assert_eq!(config.arrangement[0].monitors[1].mirror, Some(edid("A")));
    set(&file, &["arrangement"], Some((key.get)(&config))).unwrap();
    assert_eq!(
        read_back(&file).arrangement[0].monitors[1].mirror,
        Some(edid("A"))
    );
}

#[test]
fn a_mirror_that_cannot_be_is_an_error_on_its_own_line() {
    let dir = config_dir("mirror-errors");
    let file = dir.join("koema-comp.toml");
    let head = "[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"DP-1\"\n";
    let second = |keys: &str| format!("[[arrangement.monitor]]\nconnector = \"HDMI-A-1\"\n{keys}\n");
    let off = "[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"DP-1\"\nenabled = false\n";
    let turned = "[[arrangement]]\n[[arrangement.monitor]]\nconnector = \"DP-1\"\nmirror = \"HDMI-A-1\"\n";
    let cases = [
        (
            format!("{head}{}", second("mirror = \"HDMI-A-1\"")),
            "um monitor não pode espelhar a si mesmo",
        ),
        (
            format!("{head}{}", second("mirror = \"DP-9\"")),
            "o monitor espelhado não está neste conjunto",
        ),
        (
            format!("{off}{}", second("mirror = \"DP-1\"")),
            "um monitor desligado não pode ser espelhado",
        ),
        (
            format!("{turned}{}", second("mirror = \"DP-1\"")),
            "um monitor que é espelho não pode ser espelhado",
        ),
        (
            format!("{head}{}", second("mirror = 3")),
            "precisa ser o conector do monitor",
        ),
    ];
    for (text, reason) in cases {
        std::fs::write(&file, &text).unwrap();
        let loaded = load::<KoemaComp>(&dir, &KoemaComp::default());
        assert_eq!(loaded.errors.len(), 1, "{text}");
        assert!(
            loaded.errors[0].reason.contains(reason),
            "{text}: {:?}",
            loaded.errors
        );
        assert_eq!(loaded.config.arrangement, vec![], "{text}");
    }

    // a valid one, and a monitor turned off keeps its `mirror` without it being looked at
    std::fs::write(&file, format!("{head}{}", second("mirror = \"DP-1\""))).unwrap();
    assert_eq!(load::<KoemaComp>(&dir, &KoemaComp::default()).errors, vec![]);
    std::fs::write(
        &file,
        format!("{head}{}", second("enabled = false\nmirror = \"DP-9\"")),
    )
    .unwrap();
    assert_eq!(load::<KoemaComp>(&dir, &KoemaComp::default()).errors, vec![]);
}
