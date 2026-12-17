//! `timer.toml`: the times of the Pomodoro. A missing file is the usual 25, 5, 15 and 4; a file
//! that does not read changes nothing, says why, and is never written over; a value out of its
//! range keeps the value in force; what is saved is only what differs from the usual.

use std::path::PathBuf;

use koema_config::{
    example, load,
    timer::{Pomodoro, save_pomodoro},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-timer-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_a_file_the_times_are_the_usual_ones() {
    let dir = config_dir("absent");
    let loaded = load(&dir, &Pomodoro::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.warnings, vec![]);
    assert_eq!(
        loaded.config,
        Pomodoro {
            focus: 25,
            short_break: 5,
            long_break: 15,
            rounds: 4
        }
    );
    // an empty file is the same
    std::fs::write(dir.join("timer.toml"), "").unwrap();
    assert_eq!(load(&dir, &Pomodoro::default()).config, Pomodoro::default());
}

#[test]
fn the_file_gives_each_time_and_leaves_the_others_usual() {
    let dir = config_dir("valid");
    std::fs::write(
        dir.join("timer.toml"),
        "[pomodoro]\nfocus = 50\nshort_break = 10\nrounds = 2\n",
    )
    .unwrap();
    let loaded = load(&dir, &Pomodoro::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(
        loaded.config,
        Pomodoro {
            focus: 50,
            short_break: 10,
            long_break: 15,
            rounds: 2
        }
    );
}

#[test]
fn saving_and_reading_back_gives_the_same_times_and_writes_only_what_differs() {
    let dir = config_dir("save");
    let file = dir.join("timer.toml");
    let times = Pomodoro {
        focus: 45,
        short_break: 5,
        long_break: 20,
        rounds: 3,
    };
    save_pomodoro(&file, &times).unwrap();
    assert_eq!(load(&dir, &Pomodoro::default()).config, times);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("focus = 45") && text.contains("long_break = 20") && text.contains("rounds = 3"));
    assert!(
        !text.contains("short_break"),
        "the usual 5 is not written: {text}"
    );
    // back to the usual takes the keys out, and the usual is a file with nothing to say
    save_pomodoro(&file, &Pomodoro::default()).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    for key in ["focus", "short_break", "long_break", "rounds"] {
        assert!(!text.contains(key), "{key} is gone: {text}");
    }
    assert_eq!(load(&dir, &Pomodoro::default()).config, Pomodoro::default());
}

#[test]
fn saving_keeps_the_comments_and_the_keys_this_version_does_not_know() {
    let dir = config_dir("keeps");
    let file = dir.join("timer.toml");
    std::fs::write(
        &file,
        "# my times\n[pomodoro]\nfocus = 30 # a bit longer\nsound = \"bell\"\n",
    )
    .unwrap();
    save_pomodoro(
        &file,
        &Pomodoro {
            focus: 40,
            ..Pomodoro::default()
        },
    )
    .unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# my times") && text.contains("sound = \"bell\""),
        "{text}"
    );
    assert!(text.contains("focus = 40"), "{text}");
}

#[test]
fn a_file_that_is_not_toml_changes_nothing_and_is_never_written_over() {
    let dir = config_dir("broken");
    let file = dir.join("timer.toml");
    let broken = "[pomodoro\nfocus = 50\n";
    std::fs::write(&file, broken).unwrap();
    let in_force = Pomodoro {
        focus: 40,
        ..Pomodoro::default()
    };
    // the Shell starts with the usual times: the broken file leaves them, and says why
    let loaded = load(&dir, &Pomodoro::default());
    assert_eq!(loaded.config, Pomodoro::default());
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.errors[0].file, file);
    assert!(loaded.errors[0].line.is_some(), "{:?}", loaded.errors[0]);
    // later, it keeps what was in force
    assert_eq!(load(&dir, &in_force).config, in_force);
    // and saving refuses, with the same kind of error, leaving the file as the person wrote it
    let refused = save_pomodoro(&file, &in_force).unwrap_err();
    assert_eq!(refused.file, file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

#[test]
fn a_value_out_of_its_range_keeps_the_one_in_force_and_the_others_still_read() {
    let dir = config_dir("range");
    let file = dir.join("timer.toml");
    for bad in [
        "focus = 0",
        "focus = 181",
        "focus = -5",
        "focus = \"25\"",
        "focus = 25.5",
        "short_break = 0",
        "short_break = 61",
        "long_break = 121",
        "rounds = 0",
        "rounds = 13",
    ] {
        let key = bad.split(' ').next().unwrap();
        // a good key beside it, which is not the same key twice
        let good = if key == "rounds" {
            "focus = 30"
        } else {
            "rounds = 9"
        };
        std::fs::write(&file, format!("[pomodoro]\n{bad}\n{good}\n")).unwrap();
        let in_force = Pomodoro {
            focus: 40,
            short_break: 7,
            long_break: 17,
            rounds: 5,
        };
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.errors.len(), 1, "{bad}: {:?}", loaded.errors);
        assert_eq!(loaded.errors[0].line, Some(2), "{bad}");
        // the key in error keeps the value in force; the good one is read
        let config = loaded.config;
        let kept = match key {
            "focus" => config.focus == 40,
            "short_break" => config.short_break == 7,
            "long_break" => config.long_break == 17,
            _ => config.rounds == 5,
        };
        assert!(kept, "{bad}: {config:?}");
        let read = if key == "rounds" {
            config.focus == 30
        } else {
            config.rounds == 9
        };
        assert!(read, "{bad}: {config:?}");
    }
}

#[test]
fn the_extremes_of_each_range_are_valid() {
    let dir = config_dir("extremes");
    let file = dir.join("timer.toml");
    for (text, times) in [
        (
            "focus = 1\nshort_break = 1\nlong_break = 1\nrounds = 1",
            Pomodoro {
                focus: 1,
                short_break: 1,
                long_break: 1,
                rounds: 1,
            },
        ),
        (
            "focus = 180\nshort_break = 60\nlong_break = 120\nrounds = 12",
            Pomodoro {
                focus: 180,
                short_break: 60,
                long_break: 120,
                rounds: 12,
            },
        ),
    ] {
        std::fs::write(&file, format!("[pomodoro]\n{text}\n")).unwrap();
        let loaded = load(&dir, &Pomodoro::default());
        assert_eq!((loaded.errors, loaded.config), (vec![], times));
    }
}

#[test]
fn saving_a_time_out_of_its_range_is_refused_and_writes_nothing() {
    let dir = config_dir("refused");
    let file = dir.join("timer.toml");
    let refused = save_pomodoro(
        &file,
        &Pomodoro {
            focus: 0,
            ..Pomodoro::default()
        },
    );
    assert!(refused.is_err());
    assert!(!file.exists());
}

#[test]
fn the_example_file_describes_every_key_and_reads_as_the_defaults() {
    let text = example::<Pomodoro>();
    for key in ["focus", "short_break", "long_break", "rounds"] {
        assert!(text.contains(key), "{key} is in the example: {text}");
    }
    let dir = config_dir("example");
    std::fs::write(dir.join("timer.toml"), &text).unwrap();
    let loaded = load(&dir, &Pomodoro::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    assert_eq!(loaded.config, Pomodoro::default());
}
