//! A fake of the root helper `koema-painel-autologin` for the Painel's tests: a shell script that
//! the page runs (as `KOEMA_AUTOLOGIN_HELPER`) instead of `pkexec` and the real helper, with a
//! greetd config of the test's own folder (`KOEMA_GREETD_CONFIG`). It notes what it was asked and
//! edits the `[initial_session]` section of that file as the real one does; the real one's rules
//! are tested in `koema-autologin`. Nothing here can touch the machine's own greetd.

#[allow(clippy::duplicate_mod)] // the Painel's tests include both fakes
#[path = "../executable_file/mod.rs"]
mod executable_file;

use std::path::{Path, PathBuf};

/// Writes the script `autologin-helper` into `dir` and gives its path; the greetd file it edits is
/// [`config`], which does not exist until a test writes it. An earlier run's notes are removed.
pub fn install(dir: &Path) -> PathBuf {
    let file = dir.join("autologin-helper");
    let script = r#"#!/bin/sh
echo "$*" >> "$0.calls"
if [ -f "$0.exit" ]; then exit "$(cat "$0.exit")"; fi
conf="$(dirname "$0")/greetd/koemaos.toml"
[ -f "$conf" ] || exit 5
awk '/^\[/{skip=($0=="[initial_session]")} !skip' "$conf" > "$conf.new"
case "$1" in
  on) printf '[initial_session]\ncommand = "koema-comp --real-session"\nuser = "%s"\n' "$2" >> "$conf.new" ;;
  off) ;;
  *) exit 2 ;;
esac
mv "$conf.new" "$conf"
"#;
    executable_file::write_executable(&file, script);
    for kept in ["calls", "exit"] {
        let _ = std::fs::remove_file(dir.join(format!("autologin-helper.{kept}")));
    }
    file
}

/// The greetd file of the test, next to the helper.
pub fn config(dir: &Path) -> PathBuf {
    dir.join("greetd/koemaos.toml")
}

/// Writes the greetd file as the package ships it, without a login automático.
pub fn write_config(dir: &Path, extra: &str) {
    let file = config(dir);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        format!("[terminal]\nvt = 1\n\n[default_session]\ncommand = \"koema-comp --login -c koema-login\"\nuser = \"greeter\"\n{extra}"),
    )
    .unwrap();
}

/// What the helper was run with, one entry for each run.
pub fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("autologin-helper.calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// From now on the helper does nothing but end with `code`.
pub fn end_with(dir: &Path, code: i32) {
    std::fs::write(dir.join("autologin-helper.exit"), code.to_string()).unwrap();
}
