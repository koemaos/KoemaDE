//! The faixa de erros: what the configuration files and Temas have wrong now, one per line above
//! the Barra de Tarefas, each with its file to open. Every source that reads files reports what
//! it finds there now, which replaces what it reported before; the strip goes away by itself
//! when no source has an error, and once dismissed comes back only for an error it did not show.

use std::path::{Path, PathBuf};

use gettextrs::{gettext, ngettext};

use koema_config::FileError;

/// Who reads the files, each reporting on its own: an image that does not open is told on every
/// reload, apart from the Tema's errors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// Koema Comp's files, as the Protocolo Koema tells them.
    KoemaComp,
    /// `shell.toml`, `appearance.toml` and the Tema they choose.
    Themes,
    /// The papel de parede's image.
    Wallpaper,
    /// `pinned.toml`.
    Pinned,
    /// `island.toml`.
    Island,
    /// `timer.toml`.
    Timer,
    /// `weather.toml`.
    Weather,
    /// `media.toml`.
    Media,
    /// Who answers for the Notificações, when it is not the Koema Shell: no file's error, a
    /// line of its own ([`ErrorStrip::tell`]).
    Notifications,
    /// Who answers for the administrator's password, when it is not the Koema Shell: likewise.
    Polkit,
}

/// The most lines the strip shows: it takes room from the windows, and a Tema may have an
/// error on every rule.
const MAX_LINES: usize = 5;

/// One line of the strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// What its button opens; none for the line that counts the errors left out.
    pub file: Option<PathBuf>,
    /// The file, the line and the reason.
    pub text: String,
}

#[derive(Default)]
pub struct ErrorStrip {
    /// Each source's errors, in the order the sources first reported.
    reported: Vec<(Source, Vec<FileError>)>,
    /// The errors in force when it was dismissed, that are still in force.
    dismissed: Vec<FileError>,
}

impl ErrorStrip {
    /// `source` finds `errors` now, in place of what it reported before.
    pub fn report(&mut self, source: Source, errors: Vec<FileError>) {
        match self.reported.iter_mut().find(|(s, _)| *s == source) {
            Some((_, reported)) => *reported = errors,
            None => self.reported.push((source, errors)),
        }
        // one fixed and made again is new
        let now: Vec<FileError> = self.errors().into_iter().cloned().collect();
        self.dismissed.retain(|error| now.contains(error));
    }

    /// `source` has `text` to say now, or nothing: a line with no file to open, dismissed and
    /// brought back as the errors are.
    pub fn tell(&mut self, source: Source, text: Option<String>) {
        // no file: `lines` shows the reason alone
        let line = text.map(|reason| FileError {
            file: PathBuf::new(),
            line: None,
            reason,
        });
        self.report(source, line.into_iter().collect());
    }

    /// Hides the strip until an error it does not show now comes.
    pub fn dismiss(&mut self) {
        self.dismissed = self.errors().into_iter().cloned().collect();
    }

    /// What the strip shows, one line per error in force, past [`MAX_LINES`] the last one
    /// counting the rest; none without errors or while dismissed. `dir` is the configuration
    /// folder, whose files go by their name in it.
    pub fn lines(&self, dir: &Path) -> Vec<Line> {
        let errors = self.errors();
        if errors.iter().all(|error| self.dismissed.contains(error)) {
            return Vec::new();
        }
        let shown = if errors.len() > MAX_LINES {
            MAX_LINES - 1
        } else {
            errors.len()
        };
        let rest = errors.len() - shown;
        let mut lines: Vec<Line> = errors[..shown]
            .iter()
            .map(|error| {
                if error.file.as_os_str().is_empty() {
                    return Line {
                        file: None,
                        text: error.reason.clone(),
                    };
                }
                let file = error
                    .file
                    .strip_prefix(dir)
                    .unwrap_or(&error.file)
                    .display()
                    .to_string();
                let text = match error.line {
                    Some(line) => {
                        gettext("{file}, linha {line}: {reason}").replace("{line}", &line.to_string())
                    }
                    None => gettext("{file}: {reason}"),
                };
                Line {
                    file: Some(error.file.clone()),
                    // the reason last: it may hold braces of its own
                    text: text.replace("{file}", &file).replace("{reason}", &error.reason),
                }
            })
            .collect();
        if rest > 0 {
            lines.push(Line {
                file: None,
                text: ngettext("e mais {n} erro", "e mais {n} erros", rest as u32)
                    .replace("{n}", &rest.to_string()),
            });
        }
        lines
    }

    /// Every error in force once: Koema Comp and the shell both read `appearance.toml`.
    fn errors(&self) -> Vec<&FileError> {
        let mut errors: Vec<&FileError> = Vec::new();
        for error in self.reported.iter().flat_map(|(_, errors)| errors) {
            if !errors.contains(&error) {
                errors.push(error);
            }
        }
        errors
    }
}
