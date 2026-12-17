//! The Tema of the login screen: chosen by the administrator in a file of the system, never by
//! a user (the screen runs before any, as the user `greeter`, and reads no one's home). The file is
//! `/etc/koema/login.toml` with one key, `theme`, the name of a built-in Tema (`Koema Escuro`,
//! `Koema Claro`) or a CSS file's path, relative to `/etc/koema/themes/` (an absolute path replaces
//! that folder), checked and read as the Koema Shell reads its own Tema. A file that is missing,
//! has no `theme`, or whose Tema has an error leaves Koema Escuro, with the reason on stderr.
//!
//! The same file has Acessibilidade for the screen, which no user's own configuration can give
//! (it runs before any user): `text_scale` (1.0, 1.25 or 1.5), `high_contrast` and `reduce_motion`,
//! each left as the default when it is missing or not valid.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{
    appearance::{Accessibility, TEXT_SCALES},
    toml_edit::DocumentMut,
};
use koema_shell::theme::{self, BUILTIN, Tema};

/// Where the administrator's files are.
pub const SYSTEM_DIR: &str = "/etc/koema";
/// The login screen's file, in that folder.
pub const FILE: &str = "login.toml";

/// The CSS of the Tema `dir` chooses, and what was wrong with the choice if Koema Escuro is what
/// is shown instead.
pub fn css(dir: &Path) -> (String, Option<String>) {
    css_with(dir, accessibility(dir))
}

/// [`css`] with the Acessibilidade `access` (see [`accessibility_with_state`]).
pub fn css_with(dir: &Path, access: Accessibility) -> (String, Option<String>) {
    let (tema, wrong) = tema_with(dir, access);
    (tema.css, wrong)
}

/// The Tema in force, Koema Escuro when the file's does not hold, and why it does not.
pub fn tema_with(dir: &Path, access: Accessibility) -> (Tema, Option<String>) {
    let file = dir.join(FILE);
    let chosen = match koema_config::read_text(&file) {
        Ok(None) => return (builtin_with(&access), None),
        Ok(Some(text)) => match text.parse::<DocumentMut>() {
            Ok(document) => document
                .get("theme")
                .and_then(|theme| theme.as_str().map(str::to_owned)),
            Err(error) => {
                return (
                    builtin_with(&access),
                    Some(format!("{}: {error}", file.display())),
                );
            }
        },
        Err(error) => return (builtin_with(&access), Some(error.to_string())),
    };
    let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty()) else {
        let reason = gettext("{file}: falta `theme`, o nome de um Tema")
            .replace("{file}", &file.display().to_string());
        return (builtin_with(&access), Some(reason));
    };
    match theme::read_with(dir, &chosen, &access) {
        Ok(tema) => (tema, None),
        Err(errors) => {
            let reasons: Vec<_> = errors.iter().map(ToString::to_string).collect();
            (builtin_with(&access), Some(reasons.join("; ")))
        }
    }
}

/// Acessibilidade as the sessions and the login screen last left it in `state` (see
/// [`Accessibility::save_for_login`]), or, when that folder has no file, as the administrator's
/// `login.toml` in `dir` has it.
pub fn accessibility_with_state(dir: &Path, state: &Path) -> Accessibility {
    Accessibility::told_to_login(state).unwrap_or_else(|| accessibility(dir))
}

/// Acessibilidade as the file has it.
pub fn accessibility(dir: &Path) -> Accessibility {
    let document = koema_config::read_text(&dir.join(FILE))
        .ok()
        .flatten()
        .and_then(|text| text.parse::<DocumentMut>().ok());
    let get = |key: &str| document.as_ref().and_then(|document| document.get(key));
    let flag = |key: &str| get(key).and_then(|item| item.as_bool()).unwrap_or(false);
    Accessibility {
        text_scale: get("text_scale")
            .and_then(|item| item.as_float().or(item.as_integer().map(|n| n as f64)))
            .filter(|scale| TEXT_SCALES.contains(scale))
            .unwrap_or(1.0),
        high_contrast: flag("high_contrast"),
        reduce_motion: flag("reduce_motion"),
        ..Accessibility::default()
    }
}

/// Koema Escuro's CSS, built in.
#[cfg(test)]
fn builtin() -> String {
    builtin_with(&Accessibility::default()).css
}

fn builtin_with(accessibility: &Accessibility) -> Tema {
    theme::read_with(Path::new(""), BUILTIN[0].0, accessibility).expect("the built-in Tema is valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str, login: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("koema-login-theme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("themes")).unwrap();
        if let Some(login) = login {
            std::fs::write(dir.join(FILE), login).unwrap();
        }
        dir
    }

    #[test]
    fn without_a_file_the_screen_is_koema_escuro_and_says_nothing() {
        let (css, wrong) = super::css(&dir("sem-arquivo", None));
        assert_eq!(css, builtin());
        assert_eq!(wrong, None);
    }

    #[test]
    fn the_file_chooses_a_builtin_tema_or_a_css_file_of_the_system() {
        let (claro, wrong) = super::css(&dir("claro", Some("theme = \"Koema Claro\"\n")));
        assert_eq!((claro == builtin(), wrong), (false, None));
        assert_eq!(claro, theme::read(Path::new(""), "Koema Claro").unwrap().css);

        let own = dir("proprio", Some("theme = \"empresa.css\"\n"));
        std::fs::write(
            own.join("themes/empresa.css"),
            ".password-backdrop { background: red; }\n",
        )
        .unwrap();
        let (css, wrong) = super::css(&own);
        assert_eq!(wrong, None);
        assert!(css.contains("background: red"), "{css}");
    }

    #[test]
    fn what_the_sessions_and_the_screen_left_in_the_state_folder_wins_over_the_administrators_file() {
        let admin = dir("state-admin", Some("text_scale = 1.25\nhigh_contrast = true\n"));
        let state = dir("state-state", None);
        // no file, or one with no `[accessibility]`: the administrator's
        assert_eq!(accessibility_with_state(&admin, &state).text_scale, 1.25);
        std::fs::write(state.join("appearance.toml"), "").unwrap();
        assert!(accessibility_with_state(&admin, &state).high_contrast);
        // the name of the table in a comment or a text is not the table
        std::fs::write(
            state.join("appearance.toml"),
            "# [accessibility]\nnote = \"[accessibility]\"\n[wallpaper]\nimage = \"/x\"\n",
        )
        .unwrap();
        assert!(accessibility_with_state(&admin, &state).high_contrast);
        // what a session or the screen wrote: its own, the administrator's no longer counts
        std::fs::write(
            state.join("appearance.toml"),
            "[accessibility]\ntext_scale = 1.5\nscreen_reader = true\n",
        )
        .unwrap();
        let told = accessibility_with_state(&admin, &state);
        assert_eq!(told.text_scale, 1.5);
        assert!(!told.high_contrast && told.screen_reader);
        let (css, _) = css_with(&admin, told);
        assert!(css.contains("font-size"));
    }

    #[test]
    fn the_file_gives_acessibilidade_to_the_screen_and_what_is_not_valid_is_the_default() {
        let none = accessibility(&dir("acc-none", None));
        assert_eq!(none, Accessibility::default());

        let dir = dir(
            "acc",
            Some("text_scale = 1.5\nhigh_contrast = true\nreduce_motion = true\n"),
        );
        let access = accessibility(&dir);
        assert_eq!(
            (access.text_scale, access.high_contrast, access.reduce_motion),
            (1.5, true, true)
        );
        let (css, wrong) = super::css(&dir);
        // no `theme` key: the file is wrong for the Tema, and Koema Escuro is shown, in alto
        // contraste and at the scale
        assert!(wrong.is_some());
        assert_eq!(css, builtin_with(&access).css);
        assert_ne!(css, builtin());
        assert!(css.contains("font-size: 18px;"), "12px at 1.5");

        let wrong = self::dir(
            "acc-wrong",
            Some("theme = \"Koema Claro\"\ntext_scale = 3.0\nhigh_contrast = \"sim\"\n"),
        );
        assert_eq!(accessibility(&wrong), Accessibility::default());
        let (claro, _) = super::css(&wrong);
        assert_eq!(claro, theme::read(Path::new(""), "Koema Claro").unwrap().css);
    }

    #[test]
    fn a_broken_file_or_tema_leaves_koema_escuro_and_says_why() {
        for (name, login, themes) in [
            ("toml", Some("theme = \n"), None),
            ("sem-chave", Some("outra = 1\n"), None),
            ("inexistente", Some("theme = \"nao-existe.css\"\n"), None),
            (
                "css",
                Some("theme = \"ruim.css\"\n"),
                Some(".a { color: ; ; }}{\n"),
            ),
        ] {
            let dir = dir(name, login);
            if let Some(css) = themes {
                std::fs::write(dir.join("themes/ruim.css"), css).unwrap();
            }
            let (css, wrong) = super::css(&dir);
            assert_eq!(css, builtin(), "{name}");
            assert!(wrong.is_some_and(|wrong| !wrong.is_empty()), "{name}");
        }
    }
}
