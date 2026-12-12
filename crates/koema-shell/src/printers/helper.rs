//! `cups-pk-helper` (`org.opensuse.CupsPkHelper.Mechanism` on the system bus): what adds and removes
//! a printer for someone CUPS' own policy refuses. It runs as root and asks polkit first; the calls
//! allow the interactive authorization, so the session's polkit agent (the Koema Shell's own
//! prompt) asks an administrator's password. Of its actions, the ones for a network printer
//! (`printer-remote-edit`) are what these calls need, so one password covers an add (the three
//! calls below) for as long as polkit keeps it. Seen with the real service: for a user outside `wheel`
//! the service answers "Not Authorized" with no polkit agent; as root it adds a queue from `ppd` named
//! `everywhere` (CUPS asks the printer what it can do) but leaves it disabled and not accepting, which
//! the add below undoes.

use gettextrs::gettext;
use glib::{Variant, variant::ToVariant};

use super::{Admin, Error, MAX_TEXT};
use crate::notifications::cut;

const NAME: &str = "org.opensuse.CupsPkHelper.Mechanism";
const PATH: &str = "/";
/// No time limit (GDBus: `i32::MAX`): an administrator may type the password as slowly as they
/// like, and the polkit agent ends the prompt.
const TIMEOUT_MS: i32 = i32::MAX;

impl Admin {
    /// Does it through `cups-pk-helper` on `bus` (the system bus; tests' own).
    pub async fn through_helper(&self, bus: &gio::DBusConnection) -> Result<(), Error> {
        match self {
            Admin::Add { name, uri } => {
                call(bus, "PrinterAdd", (name, uri, "everywhere", "", "").to_variant()).await?;
                let enabled = async {
                    call(bus, "PrinterSetEnabled", (name, true).to_variant()).await?;
                    call(bus, "PrinterSetAcceptJobs", (name, true, "").to_variant()).await
                }
                .await;
                if enabled.is_err() {
                    // a disabled queue left behind would make a retry say it exists
                    let _ = call(bus, "PrinterDelete", (name,).to_variant()).await;
                }
                enabled
            }
            Admin::Remove { name } => call(bus, "PrinterDelete", (name,).to_variant()).await,
        }
    }
}

/// One method of the service; it answers with an error text, empty when it worked.
async fn call(bus: &gio::DBusConnection, method: &str, args: Variant) -> Result<(), Error> {
    let reply = bus
        .call_future(
            Some(NAME),
            PATH,
            NAME,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            TIMEOUT_MS,
        )
        .await
        .map_err(|error| failure(&error))?;
    match reply.get::<(String,)>() {
        Some((text,)) if text.is_empty() => Ok(()),
        Some((text,)) => Err(Error::Refused(cut(&text, MAX_TEXT))),
        None => Err(Error::Helper(gettext(
            "resposta inesperada do auxiliar de impressão",
        ))),
    }
}

/// What a failed call means: polkit's "no" (the password refused, the prompt closed) is the same
/// as CUPS'; no service is a machine without the package.
fn failure(error: &glib::Error) -> Error {
    let name = gio::DBusError::remote_error(error);
    let text = error.message();
    // the service says "Not Authorized for action: …" (the name of the error varies)
    if name.as_deref().is_some_and(|n| n.ends_with("NotAuthorized")) || text.contains("Not Authorized") {
        return Error::NotAuthorized;
    }
    if name
        .as_deref()
        .is_some_and(|n| n.ends_with("ServiceUnknown") || n.ends_with("NameHasNoOwner"))
    {
        return Error::Refused(gettext(
            "O auxiliar de impressão (cups-pk-helper) não está instalado.",
        ));
    }
    Error::Helper(cut(text, MAX_TEXT))
}
