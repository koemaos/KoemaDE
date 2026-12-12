//! The papel de parede in force: the image `appearance.toml` chooses, or the Plumagem of the
//! scheme in force without one, decoded once and kept while a newly chosen one does not open. Its
//! mode and colour are the file's as they are.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use koema_config::{
    Model,
    appearance::{Appearance, ColorScheme, Wallpaper},
};

use koema_config::FileError;

/// Where the image shown comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    /// The KoemaOS papel de parede, built into the shell, in light or dark.
    Plumagem(ColorScheme),
}

/// The Plumagem's PNG in `scheme`, embedded as the built-in Temas' symbols are.
pub fn plumagem(scheme: ColorScheme) -> &'static [u8] {
    match scheme {
        ColorScheme::Dark => include_bytes!("../wallpapers/koema-plumagem-escuro-3840x2160.png"),
        ColorScheme::Light => include_bytes!("../wallpapers/koema-plumagem-claro-3840x2160.png"),
    }
}

/// `T` is the decoded image: GTK's texture in the shell.
pub struct InForce<T> {
    /// The image shown and where it came from.
    image: Option<(Source, T)>,
}

impl<T> Default for InForce<T> {
    fn default() -> Self {
        Self { image: None }
    }
}

impl<T> InForce<T> {
    /// The image shown; `None` for the colour alone.
    pub fn image(&self) -> Option<&T> {
        self.image.as_ref().map(|(_, image)| image)
    }

    /// Puts `wallpaper`'s image in force, or the Plumagem in `scheme` without one, opening it
    /// with `decode` unless it is the one shown; `dir` is the configuration directory, which a
    /// relative path starts from. An image that does not open leaves the one shown, and is an
    /// error of `appearance.toml` each time it is followed, until it opens.
    pub fn follow(
        &mut self,
        dir: &Path,
        wallpaper: &Wallpaper,
        scheme: ColorScheme,
        decode: impl FnOnce(&Source) -> Result<T, String>,
    ) -> Result<(), FileError> {
        let source = match wallpaper.image.as_deref() {
            None => Source::Plumagem(scheme),
            Some("") => {
                self.image = None;
                return Ok(());
            }
            // an absolute path replaces the directory
            Some(image) => Source::File(dir.join(image)),
        };
        if self.image.as_ref().is_some_and(|(shown, _)| *shown == source) {
            return Ok(());
        }
        let image = decode(&source).map_err(|error| FileError {
            file: dir.join(Appearance::FILE),
            line: None,
            reason: match &source {
                Source::File(file) => gettext("papel de parede: a imagem {file} não abre: {error}")
                    .replace("{file}", &file.display().to_string()),
                Source::Plumagem(_) => gettext("papel de parede: a Plumagem não abre: {error}"),
            }
            .replace("{error}", &error),
        })?;
        self.image = Some((source, image));
        Ok(())
    }
}
