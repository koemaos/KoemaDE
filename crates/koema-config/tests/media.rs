//! `media.toml`: the covers are on and the lyrics off while the file says nothing; a value that is
//! not valid keeps the one in force; what is saved is only what differs from the usual.

use std::path::PathBuf;

use koema_config::{
    load,
    media::{Color, MAX_APPS, Options, Size, Width, save, save_apps},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-media-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_a_file_the_covers_are_on_and_the_lyrics_off() {
    let dir = config_dir("absent");
    let loaded = load(&dir, &Options::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    assert!(loaded.config.cover);
    assert!(!loaded.config.lyrics && !loaded.config.lyrics_search);
    assert!(!loaded.config.lyrics_in_title);
    assert_eq!(loaded.config, Options::default());
}

#[test]
fn the_file_gives_each_key_and_a_bad_one_keeps_the_value_in_force() {
    let dir = config_dir("keys");
    std::fs::write(
        dir.join("media.toml"),
        "cover = false\nlyrics = true\nlyrics_search = true\nlyrics_size = \"large\"\nlyrics_width = \"huge\"\nlyrics_color = \"#FFaa00\"\nlyrics_apps = [\"a\", \"b\", \"a\"]\nlyrics_apps_off = [\"b\"]\n",
    )
    .unwrap();
    let loaded = load(&dir, &Options::default());
    assert_eq!(loaded.errors.len(), 1, "{:?}", loaded.errors);
    assert!(loaded.errors[0].to_string().contains("lyrics_width"), "{}", loaded.errors[0]);
    let o = loaded.config;
    assert!(!o.cover && o.lyrics && o.lyrics_search);
    assert_eq!((o.size, o.width), (Size::Large, Width::Follow));
    assert_eq!(o.color, Color::Custom("#ffaa00".into()));
    assert_eq!(o.apps, ["a", "b"]);
    assert!(o.app_on("a") && !o.app_on("b"));
}

#[test]
fn only_what_differs_from_the_usual_is_saved_and_the_rest_of_the_file_stays() {
    let dir = config_dir("save");
    let file = dir.join("media.toml");
    std::fs::write(&file, "# mine\nunknown = 1\n").unwrap();
    let options = Options { lyrics: true, size: Size::Small, ..Options::default() };
    save(&file, &options).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("# mine") && text.contains("unknown = 1"), "{text}");
    assert!(text.contains("lyrics = true") && text.contains("lyrics_size = \"small\""), "{text}");
    assert!(!text.contains("cover"), "{text}");
    assert_eq!(load(&dir, &Options::default()).config.size, Size::Small);
    // back to the usual takes the keys out
    save(&file, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("lyrics"), "{text}");
}

#[test]
fn the_list_of_applications_notes_each_new_one_on_and_keeps_those_turned_off() {
    let mut options = Options::default();
    for n in 0..MAX_APPS {
        assert!(options.note_app(&format!("app{n}")));
    }
    options.apps_off.push("app0".into());
    assert!(!options.note_app("app3"), "seen already");
    assert!(options.note_app("novo"));
    assert_eq!(options.apps.len(), MAX_APPS);
    assert!(options.apps.contains(&"app0".to_owned()), "the one turned off stays");
    assert!(!options.apps.contains(&"app1".to_owned()), "the oldest one that is on leaves");
    assert!(options.app_on("novo"));
    let dir = config_dir("apps");
    let file = dir.join("media.toml");
    save_apps(&file, &options.apps).unwrap();
    assert_eq!(load(&dir, &Options::default()).config.apps, options.apps);
}
