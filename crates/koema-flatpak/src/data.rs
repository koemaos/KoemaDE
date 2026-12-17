//! The data an app keeps in `~/.var/app/<id>`, deleted only when the person asked and only after the
//! app is gone. Links are removed and never followed: a link inside the folder (to the person's
//! pictures, say) goes, and what it points to stays.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
};

use gettextrs::gettext;

use crate::{Error, validate};

fn remove_tree(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        // a folder the app made unreadable is opened first
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
        for entry in fs::read_dir(path)? {
            remove_tree(&entry?.path())?;
        }
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

/// Deletes `var_app/<id>`. An id that is not valid deletes nothing. A folder that is not there is not
/// an error.
pub fn remove(var_app: &Path, id: &str) -> Result<(), Error> {
    validate::check_id(id)?;
    match remove_tree(&var_app.join(id)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other.map_err(|e| Error::io(gettext("apagar os dados do aplicativo"), e)),
    }
}
