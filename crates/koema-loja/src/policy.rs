//! What this account may see, install and turn on: the answers of its Controle parental
//! (`koema_shell::accounts::parental`, started by the program with the session's user). What an
//! unreadable answer means is decided there: the strictest, and this module follows it.

use std::collections::HashMap;

use koema_shell::accounts::parental::{self, Control};

use crate::catalog::App;

/// The limits as they are now.
pub fn control() -> Control {
    parental::current()
}

/// Whether the reader has answered once. Until it has, the catalogue is held back: nothing that a
/// controlled account might not see is shown.
pub fn ready() -> bool {
    parental::session_ready()
}

/// Whether `rating` is of the kind the limits are written in.
pub fn is_oars(rating: &crate::catalog::ContentRating) -> bool {
    matches!(rating.kind.as_str(), "oars-1.0" | "oars-1.1")
}

/// Whether an app with this rating (OARS values by section) may be shown. A rating of another
/// kind than OARS is no rating. The `show_unrated` choice of the administrator is in `control`.
pub fn shows_rating(control: &Control, rating: Option<&crate::catalog::ContentRating>) -> bool {
    // the common account: nothing limited, and no map is made for each app
    if !control.controlled() {
        return true;
    }
    let map: Option<HashMap<String, String>> = rating
        .filter(|rating| is_oars(rating))
        .map(|rating| rating.levels.iter().cloned().collect());
    control.allows_rating(map.as_ref())
}

/// Whether the account may see `app` (its card's rating).
pub fn shows(control: &Control, app: &App) -> bool {
    shows_rating(control, app.rating.as_ref())
}

/// Whether a package with no entry in the catalogue (so, no rating) may be shown.
pub fn shows_unrated() -> bool {
    parental::current().allows_rating(None)
}

/// Whether the account may install apps at all (not before the reader has answered).
pub fn may_install() -> bool {
    ready() && parental::current().may_install()
}

/// Whether the account may install a Flatpak: the Loja's is a system-wide installation, and
/// malcontent keeps that permission apart.
pub fn may_install_flatpak() -> bool {
    ready() && parental::current().may_install_system()
}

/// Whether this account may use what comes from outside the repositories and Flathub: AppImage and
/// the AUR. One answer for both: an account with a Controle parental has neither, and no `store.toml`
/// turns them on.
pub fn outside_sources_allowed() -> bool {
    ready() && parental::current().allows_outside_sources()
}

/// Whether this account may have AppImages turned on.
pub fn appimages_allowed() -> bool {
    outside_sources_allowed()
}
