//! Starting a kept app (`koema-appimage-abrir <id>`, the `Exec=` of its menu entry). It does not
//! hash the file: a hundred megabytes read at every start is not worth what it would catch, and
//! the person who can write the folder can write the record too. It refuses what is not ours (a bad
//! id, a record that does not fit its folder, a link in place of the file).
//!
//! Without a previous version the program is replaced by the app (`exec`). With one, it stays to
//! watch the first start: when the app is still up after `GRACE`, or ended with success sooner, the
//! previous version is deleted; when the app ends sooner with an error, the person is told how to
//! go back.

use std::{
    ffi::OsString,
    os::unix::process::ExitStatusExt,
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use gettextrs::gettext;

use crate::{
    error::Error,
    store::{Store, plain_file},
};

/// How long a new version must stay up for the previous one to go.
pub const GRACE: Duration = Duration::from_secs(10);

pub struct Target {
    pub program: PathBuf,
    pub name: String,
    pub has_previous: bool,
}

/// The record and the file of `id`, checked for structure and links, not for contents.
pub fn target(store: &Store, id: &str) -> Result<Target, Error> {
    let record = store.record(id)?;
    let folder = store.folder(id);
    plain_file(&folder.join(&record.file))?;
    let has_previous = record
        .previous
        .as_ref()
        .is_some_and(|p| plain_file(&folder.join(&p.file)).is_ok());
    Ok(Target {
        program: folder.join(&record.file),
        name: record.name,
        has_previous,
    })
}

/// The sentence for an app that did not start after an update.
pub fn failure_text(name: &str) -> String {
    gettext("O aplicativo {} não abriu depois da atualização. Escolha \"voltar à versão anterior\" no Painel de Configurações ou na Loja.")
        .replacen("{}", name, 1)
}

/// Runs the app with `args` and watches its first start; returns its exit code. `notify` gets the
/// sentence when it did not start.
pub fn watch(
    store: &Store,
    id: &str,
    args: &[OsString],
    grace: Duration,
    notify: &dyn Fn(&str),
) -> Result<i32, Error> {
    let target = target(store, id)?;
    let mut child = Command::new(&target.program)
        .args(args)
        .spawn()
        .map_err(|e| Error::io(gettext("abrir o aplicativo"), e))?;
    let started = Instant::now();
    let code = |s: std::process::ExitStatus| s.code().unwrap_or(128 + s.signal().unwrap_or(0));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    let _ = store.drop_previous(id);
                } else if target.has_previous {
                    notify(&failure_text(&target.name));
                }
                return Ok(code(status));
            }
            Ok(None) if started.elapsed() >= grace => break,
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(e) => return Err(Error::io(gettext("abrir o aplicativo"), e)),
        }
    }
    if target.has_previous {
        let _ = store.drop_previous(id);
    }
    child
        .wait()
        .map(code)
        .map_err(|e| Error::io(gettext("abrir o aplicativo"), e))
}
