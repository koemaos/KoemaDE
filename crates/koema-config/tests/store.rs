//! `store.toml`: every switch of the Loja is off without the file or the key; one key is written at
//! a time, comments and unknown keys stay, and a key put back to off leaves the file.

use std::path::PathBuf;

use koema_config::{
    load,
    store::{Store, Switch, save},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-store-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_a_file_everything_is_off() {
    let dir = config_dir("absent");
    let loaded = load(&dir, &Store::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config, Store::default());
}

#[test]
fn a_switch_is_written_alone_and_off_takes_it_out() {
    let dir = config_dir("write");
    let file = dir.join("store.toml");
    std::fs::write(&file, "# my store\n[sources]\nflatpak = false # not yet\nmystery = 1\n").unwrap();
    save(&file, Switch::Aur, true).unwrap();
    save(&file, Switch::AppimagesUpdateInPainel, true).unwrap();
    let loaded = load(&dir, &Store::default());
    assert_eq!(
        loaded.config,
        Store {
            aur: true,
            appimages_update_in_painel: true,
            ..Store::default()
        }
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("# my store") && text.contains("mystery = 1"), "{text}");
    save(&file, Switch::Aur, false).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("aur"), "{text}");
    assert!(load(&dir, &Store::default()).config.appimages_update_in_painel);
}

#[test]
fn a_value_that_is_not_true_or_false_is_an_error_and_changes_nothing() {
    let dir = config_dir("wrong");
    std::fs::write(dir.join("store.toml"), "[sources]\nflatpak = \"yes\"\n").unwrap();
    let loaded = load(&dir, &Store::default());
    assert_eq!(loaded.errors.len(), 1, "{:?}", loaded.errors);
    assert!(!loaded.config.flatpak);
}
