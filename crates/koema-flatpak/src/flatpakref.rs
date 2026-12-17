//! A `.flatpakref` file, read as hostile text: it is only parsed. It names an app and the repository
//! that app comes from; in this version only Flathub's is accepted, with its address and key as they
//! are in `flathub.rs`, and anything else is refused with `RefError::OtherRemote`. Nothing the file
//! says is opened, fetched or added: the app is installed through the normal plan on the `flathub`
//! remote, after the person has seen it.

use std::fmt;

use gettextrs::gettext;
use glib::{KeyFile, KeyFileFlags};

use crate::{Request, flathub, validate};

const MAX_FILE: usize = 64 * 1024;
const GROUP: &str = "Flatpak Ref";
const FLATHUB_REPO_FILE: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakRef {
    pub id: String,
    pub branch: String,
    /// The file's own title for the app, as plain text; the app's real name is the catalogue's.
    pub title: Option<String>,
}

impl FlatpakRef {
    /// The installation this file asks for, on Flathub's remote.
    pub fn request(&self) -> Request {
        Request::Install { remote: flathub::NAME.into(), id: self.id.clone(), branch: self.branch.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefError {
    TooBig,
    /// Not a key file, no `[Flatpak Ref]`, or a name, branch or address that is not valid.
    Invalid,
    /// It asks for a runtime, not an app.
    NotAnApp,
    /// The repository (or its key, or the one for the runtimes) is not Flathub's. Shown as plain text.
    OtherRemote(String),
}

impl fmt::Display for RefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            RefError::TooBig => gettext("O arquivo é grande demais para ser um .flatpakref."),
            RefError::Invalid => gettext("O arquivo .flatpakref está quebrado ou tem dados que não são válidos."),
            RefError::NotAnApp => gettext("O arquivo pede um componente do sistema, e não um aplicativo."),
            RefError::OtherRemote(url) => gettext(
                "O aplicativo vem de {}, e não do Flathub. Esta versão da Loja só instala aplicativos do Flathub.",
            )
            .replacen("{}", url, 1),
        })
    }
}

impl std::error::Error for RefError {}

fn same_address(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Reads the text of a `.flatpakref`.
pub fn read(text: &str) -> Result<FlatpakRef, RefError> {
    if text.len() > MAX_FILE {
        return Err(RefError::TooBig);
    }
    // glib's own string conversion panics on a NUL
    if text.contains('\0') {
        return Err(RefError::Invalid);
    }
    let file = KeyFile::new();
    file.load_from_data(text, KeyFileFlags::NONE).map_err(|_| RefError::Invalid)?;
    let get = |key: &str| file.string(GROUP, key).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let id = get("Name").filter(|n| validate::id(n)).ok_or(RefError::Invalid)?;
    let branch = match get("Branch") {
        Some(b) if validate::branch(&b) => b,
        Some(_) => return Err(RefError::Invalid),
        None => "master".into(),
    };
    if file.boolean(GROUP, "IsRuntime").unwrap_or(false) {
        return Err(RefError::NotAnApp);
    }
    let url = get("Url").ok_or(RefError::Invalid)?;
    if !same_address(&url, flathub::URL) {
        return Err(RefError::OtherRemote(crate::text::plain(&url, 120)));
    }
    if let Some(key) = get("GPGKey") {
        let bytes = glib::base64_decode(&key.split_whitespace().collect::<String>());
        if !flathub::is_flathub_key(&bytes) {
            return Err(RefError::OtherRemote(gettext("um repositório com outra chave de assinatura")));
        }
    }
    if let Some(repo) = get("RuntimeRepo")
        && !same_address(&repo, FLATHUB_REPO_FILE)
    {
        return Err(RefError::OtherRemote(crate::text::plain(&repo, 120)));
    }
    Ok(FlatpakRef { id, branch, title: get("Title").map(|t| crate::text::plain(&t, 120)).filter(|t| !t.is_empty()) })
}
