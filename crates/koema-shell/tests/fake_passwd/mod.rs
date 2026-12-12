//! A fake `passwd` for tests: a shell script that says what Arch's `passwd` (shadow 4.20.4) says
//! under `LC_ALL=C` and checks the answers against a known current password.
//! The tests of the page and of the driver run this and never the real `passwd`: nothing here can
//! change a password of the machine it runs on.

#[allow(clippy::duplicate_mod)] // the Painel's tests include both fakes
#[path = "../executable_file/mod.rs"]
mod executable_file;

use std::path::{Path, PathBuf};

/// The current password the fake knows.
pub const CURRENT: &str = "atualcerta";

/// Writes the script `passwd` into `dir` and gives its path. What it does:
/// - a wrong current password: `Authentication failure`, exit 10;
/// - the new one equal to the current: `The password has not been changed.` and the new password
///   asked again, as `passwd` does;
/// - a new one that starts with `fraca`: `BAD PASSWORD: ...` and asked again;
/// - a confirmation that differs: `Sorry, passwords do not match.`, exit 10;
/// - a new one that starts with `dorme`: never ends; `estranha`: an unknown message, exit 3;
/// - otherwise `password updated successfully`, exit 0, and the new password is in `passwd.changed`.
///
/// `passwd.pid` has the process's id, which is gone once the driver reaped it.
pub fn install(dir: &Path) -> PathBuf {
    let file = dir.join("passwd");
    let script = format!(
        r#"#!/bin/sh
echo $$ > "$0.pid"
printf 'Current password: '
IFS= read -r current
printf '\n'
if [ "$current" != '{CURRENT}' ]; then
  echo 'passwd: Authentication failure'
  echo 'passwd: password unchanged'
  exit 10
fi
while :; do
  printf 'New password: '
  IFS= read -r new
  printf '\n'
  case "$new" in
    '{CURRENT}') echo 'The password has not been changed.' ;;
    fraca*) echo 'BAD PASSWORD: The password is shorter than 8 characters' ;;
    *) break ;;
  esac
done
printf 'Retype new password: '
IFS= read -r again
printf '\n'
if [ "$new" != "$again" ]; then
  echo 'Sorry, passwords do not match.'
  echo 'passwd: Failed preliminary check by password service'
  echo 'passwd: password unchanged'
  exit 10
fi
case "$new" in
  dorme*) exec sleep 60 ;;
  estranha*) echo 'passwd: something nobody foresaw'; exit 3 ;;
esac
printf '%s' "$new" > "$0.changed"
echo 'passwd: password updated successfully'
"#
    );
    executable_file::write_executable(&file, script);
    // nothing of an earlier run
    for kept in ["pid", "changed"] {
        let _ = std::fs::remove_file(dir.join(format!("passwd.{kept}")));
    }
    file
}

/// The new password the fake accepted, if it did.
pub fn changed_to(program: &Path) -> Option<String> {
    std::fs::read_to_string(format!("{}.changed", program.display())).ok()
}

/// Whether the process the fake ran as is gone (reaped, not only dead).
pub fn gone(program: &Path) -> bool {
    let pid = std::fs::read_to_string(format!("{}.pid", program.display())).unwrap();
    !Path::new("/proc").join(pid.trim()).exists()
}
