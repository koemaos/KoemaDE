//! `[accessibility]` in `appearance.toml`: the text scale and three switches.

use std::path::PathBuf;

use koema_config::{
    appearance::{Accessibility, Appearance},
    load,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_the_section_everything_is_off_at_the_normal_size() {
    assert_eq!(
        Appearance::default().accessibility,
        Accessibility {
            text_scale: 1.0,
            high_contrast: false,
            reduce_motion: false,
            screen_reader: false,
        }
    );
}

#[test]
fn the_file_sets_the_four_options() {
    let dir = config_dir("accessibility-valid");
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.25\nhigh_contrast = true\nreduce_motion = true\nscreen_reader = true\n",
    )
    .unwrap();
    let loaded = load(&dir, &Appearance::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    assert_eq!(
        loaded.config.accessibility,
        Accessibility {
            text_scale: 1.25,
            high_contrast: true,
            reduce_motion: true,
            screen_reader: true,
        }
    );
    // a whole number is accepted for 1.0
    std::fs::write(dir.join("appearance.toml"), "[accessibility]\ntext_scale = 1\n").unwrap();
    assert_eq!(
        load(&dir, &Appearance::default()).config.accessibility.text_scale,
        1.0
    );
}

#[test]
fn an_invalid_value_keeps_the_one_in_force_and_is_an_error_of_its_key() {
    let dir = config_dir("accessibility-invalid");
    let in_force = Appearance {
        accessibility: Accessibility {
            text_scale: 1.5,
            high_contrast: true,
            ..Accessibility::default()
        },
        ..Appearance::default()
    };
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\ntext_scale = 2.0\nhigh_contrast = \"sim\"\nreduce_motion = true\n",
    )
    .unwrap();
    let loaded = load(&dir, &in_force);
    // the valid key applies; the invalid ones keep what was in force
    assert!(loaded.config.accessibility.reduce_motion);
    assert_eq!(loaded.config.accessibility.text_scale, 1.5);
    assert!(loaded.config.accessibility.high_contrast);
    let reasons: Vec<_> = loaded.errors.iter().map(|e| e.reason.as_str()).collect();
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(reasons.iter().any(|r| r.contains("1.25")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.contains("true")), "{reasons:?}");
}

/// WCAG's relative luminance and contrast ratio of two colours given as 0 to 1 channels.
fn contrast([a, b]: [[f64; 4]; 2]) -> f64 {
    let luminance = |[r, g, b, _]: [f64; 4]| {
        let linear = |c: f64| match c <= 0.04045 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn the_high_contrast_palettes_reach_7_to_1_and_their_borders_show() {
    use koema_config::appearance::ColorScheme;
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let p = scheme.high_contrast_palette();
        for (name, pair, least) in [
            ("text", [p.text, p.background], 7.0),
            ("dimmed", [p.dimmed, p.background], 7.0),
            ("accent", [p.accent, p.background], 7.0),
            ("on accent", [p.on_accent, p.accent], 7.0),
            ("border", [p.border, p.background], 3.0),
        ] {
            assert!(contrast(pair) >= least, "{scheme:?} {name}: {}", contrast(pair));
        }
        // the frame's borders: the active one in the highlight, both visible against the bar
        let frame = scheme.high_contrast_frame();
        assert!(contrast([frame.border, frame.bar]) >= 3.0);
        assert!(contrast([frame.active_border, frame.bar]) >= 3.0);
        assert!(contrast([frame.title, frame.bar]) >= 7.0);
        assert!(contrast([frame.inactive_title, frame.bar]) >= 7.0);
        assert_ne!(frame.border, frame.active_border);
    }
}

#[test]
fn the_appearance_picks_the_variant_with_the_switch() {
    use koema_config::appearance::ColorScheme;
    let mut appearance = Appearance::default();
    assert_eq!(appearance.frame(ColorScheme::Dark), ColorScheme::Dark.frame());
    appearance.accessibility.high_contrast = true;
    assert_eq!(
        appearance.frame(ColorScheme::Dark),
        ColorScheme::Dark.high_contrast_frame()
    );
    assert_eq!(
        appearance.palette(ColorScheme::Dark),
        ColorScheme::Dark.high_contrast_palette()
    );
}

#[test]
fn the_login_screen_has_its_own_file_which_a_session_writes_in_place_and_never_makes() {
    let dir = config_dir("login-state");
    // not made by the package: nothing is written, and the screen follows the defaults
    let all = Accessibility {
        text_scale: 1.5,
        high_contrast: true,
        reduce_motion: true,
        screen_reader: true,
    };
    assert!(all.save_for_login(&dir).is_err());
    assert!(!dir.join("appearance.toml").exists());
    assert_eq!(Accessibility::for_login(&dir), Accessibility::default());

    std::fs::write(dir.join("appearance.toml"), "").unwrap();
    all.save_for_login(&dir).unwrap();
    assert_eq!(Accessibility::for_login(&dir), all);
    // the file stays the same file: the people who write it cannot replace the greeter's
    let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(dir.join("appearance.toml")).unwrap());
    Accessibility::default().save_for_login(&dir).unwrap();
    let again = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(dir.join("appearance.toml")).unwrap());
    assert_eq!(inode, again);
    assert_eq!(Accessibility::for_login(&dir), Accessibility::default());
}

#[test]
fn super_alt_s_toggles_the_screen_reader_in_a_session_and_has_no_default_in_a_window() {
    use koema_config::shortcuts::{Action, Modifier};
    let keys = Action::ToggleScreenReader
        .default_keys(Modifier::Super)
        .expect("a default");
    assert!(keys.logo && keys.alt && !keys.ctrl && !keys.shift && !keys.main);
    assert_eq!(keys.key, xkbcommon::xkb::Keysym::s);
    assert_eq!(Action::ToggleScreenReader.default_keys(Modifier::Alt), None);
}

#[test]
fn the_login_screen_takes_only_the_four_options_from_the_file_everybody_can_write() {
    let dir = config_dir("login-only-four");
    let file = dir.join("appearance.toml");
    let read = || Accessibility::told_to_login(&dir);
    assert_eq!(read(), None, "no file");
    // a mention in a comment, a string or another table is not the table
    std::fs::write(
        &file,
        "# [accessibility]\nnote = \"[accessibility]\"\n[wallpaper]\nimage = \"/etc/x\"\n",
    )
    .unwrap();
    assert_eq!(read(), None);
    // not TOML: nothing is told
    std::fs::write(&file, "[accessibility\nscreen_reader = true\n").unwrap();
    assert_eq!(read(), None);
    // the table, with what is not one of the four ignored, and a value that is not valid default
    std::fs::write(
        &file,
        "color_scheme = 3\n[wallpaper]\nimage = \"/etc/shadow\"\n[accessibility]\nscreen_reader = true\n\
         text_scale = 9.0\nhigh_contrast = true\nother = [1]\n[accessibility.deep]\nx = 1\n",
    )
    .unwrap();
    assert_eq!(
        read(),
        Some(Accessibility {
            text_scale: 1.0,
            high_contrast: true,
            reduce_motion: false,
            screen_reader: true,
        })
    );
    assert!(Accessibility::for_login(&dir).screen_reader);
}

#[test]
fn the_login_file_is_written_in_place_and_a_reader_never_sees_it_empty_or_cut() {
    use std::os::unix::fs::MetadataExt;
    let dir = config_dir("login-in-place");
    let file = dir.join("appearance.toml");
    // an old file longer than what is written, with a tail that is not TOML
    std::fs::write(
        &file,
        format!(
            "# {}\n[accessibility]\nxxxxxxxx = \"{}\"\n",
            "a".repeat(300),
            "z".repeat(300)
        ),
    )
    .unwrap();
    let inode = std::fs::metadata(&file).unwrap().ino();
    let on = Accessibility {
        text_scale: 1.5,
        high_contrast: true,
        reduce_motion: true,
        screen_reader: true,
    };
    on.save_for_login(&dir).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let content = "[accessibility]\ntext_scale = 1.5\nhigh_contrast = true\nreduce_motion = true\nscreen_reader = true\n";
    assert_eq!(text.len(), koema_config::appearance::LOGIN_FILE_SIZE);
    assert!(
        text.starts_with(content) && text[content.len()..].trim().is_empty(),
        "{text:?}"
    );
    assert_eq!(std::fs::metadata(&file).unwrap().ino(), inode);

    // a reader at the same time sees one of the two states, never an empty or a cut file
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = stop.clone();
    let reader = std::thread::spawn({
        let dir = dir.clone();
        move || {
            let mut reads = 0u32;
            while !seen.load(std::sync::atomic::Ordering::Relaxed) {
                assert!(Accessibility::told_to_login(&dir).is_some(), "read {reads}");
                reads += 1;
            }
            reads
        }
    });
    for round in 0..3000 {
        let wanted = Accessibility {
            screen_reader: round % 2 == 0,
            ..Accessibility::default()
        };
        wanted.save_for_login(&dir).unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(reader.join().unwrap() > 0);
}

#[test]
fn two_writers_of_the_login_file_leave_it_whole_and_one_of_the_two_and_a_long_one_is_cut() {
    use koema_config::appearance::LOGIN_FILE_SIZE;
    let dir = config_dir("login-two-writers");
    let file = dir.join("appearance.toml");
    // longer than the file is kept (blank lines, so that it reads the same all along)
    std::fs::write(&file, format!("[accessibility]\n{}", "\n".repeat(10_000))).unwrap();
    let short = Accessibility::default();
    let long = Accessibility {
        text_scale: 1.5,
        high_contrast: true,
        reduce_motion: true,
        screen_reader: true,
    };
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = std::thread::spawn({
        let (dir, file, stop) = (dir.clone(), file.clone(), stop.clone());
        move || {
            // two writers that cut and then lengthened it would leave NULs and other lengths
            let mut cut = false;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let read = Accessibility::told_to_login(&dir);
                // a read that catches a write half way may mix the two contents (a limit: readers
                // take no lock, which a user could hold to hang the login screen), but a mix that
                // is not valid is read again, and never taken for a file that says nothing
                assert!(read.is_some(), "{read:?}");
                let bytes = std::fs::read(&file).unwrap();
                cut |= bytes.len() == LOGIN_FILE_SIZE;
                assert!(
                    !bytes.contains(&0),
                    "NUL in {:?}",
                    String::from_utf8_lossy(&bytes)
                );
                assert!(!cut || bytes.len() == LOGIN_FILE_SIZE, "length {}", bytes.len());
            }
        }
    });
    let writers: Vec<_> = [short, long]
        .into_iter()
        .map(|wanted| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                for _ in 0..2000 {
                    wanted.save_for_login(&dir).unwrap();
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    watcher.join().unwrap();
    let read = Accessibility::told_to_login(&dir);
    assert!(read == Some(short) || read == Some(long), "{read:?}");
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes.len(), LOGIN_FILE_SIZE);
    assert!(!bytes.contains(&0));
}
