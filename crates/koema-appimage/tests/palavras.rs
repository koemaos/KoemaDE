//! The launcher's words come out in English with a catalogue: one test, alone in its process,
//! because the locale and the gettext domain belong to the process.

use std::{fs, process::Command};

#[test]
fn the_failure_sentence_is_translated() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("koema-appimage/palavras");
    let _ = fs::remove_dir_all(&dir);
    let mo = dir.join("en/LC_MESSAGES");
    fs::create_dir_all(&mo).unwrap();
    let po = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../po/en.po");
    let made = Command::new("msgfmt")
        .arg("-o")
        .arg(mo.join("koema-loja.mo"))
        .arg(po)
        .status()
        .expect("msgfmt");
    assert!(made.success());
    // SAFETY: the only test of this process, no other thread yet.
    unsafe {
        std::env::set_var("LC_ALL", "en_US.UTF-8");
        std::env::set_var("LANGUAGE", "en");
        koema_appimage::bind_texts(dir.to_str().unwrap());
    }
    let text = koema_appimage::launch::failure_text("Tool");
    assert!(
        text.contains("go back to the previous version") && text.contains("Tool"),
        "{text}"
    );
}
